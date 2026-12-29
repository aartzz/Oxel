//! The releases of a repository, or one of them with everything about it.

use std::{collections::HashSet, rc::Rc};

use github::code::{Release, TagItem};
use gpui_kit::{prelude::*, *};
use render::html::Block;
use serde_json::Value;
use store::Change;
use sync::{
    Priority, Want, code as wants,
    releases::{self, ReleaseChange},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Octicon, Scrollbar, TextBetween, Tooltip, color, keep_selection, octicon, time,
};

use super::{act, ask_checked, can_write, files::Files};
use crate::{
    Page, Route, avatar,
    bits::{hstack, leads_to, login, page_room, page_row, strong, tag, vstack},
    code::{FRESH, Refresh, releases_or_tags, state_box_outline},
    content::{Draw, Fold, OnFold, OnJump, PART, text_between},
    hub,
    picker::{Picker, PickerEvent, PickerItem, PickerVisual},
    repos::small_note,
    thread::REACTIONS,
};

#[derive(Debug, Clone, Copy, PartialEq)]
enum ReleaseRow {
    Head(usize),
    Block(usize, usize),
    Assets(usize),
}

pub struct ReleasesPage {
    account: u64,
    repo: String,
    /// The tag of the only release shown here.
    only: Option<String>,
    keys: HashSet<String>,
    /// The first that is no pre-release, by its number.
    latest: Option<u64>,
    releases: Vec<Release>,
    blocks: Vec<Vec<Block>>,
    rows: Vec<ReleaseRow>,
    folds: HashSet<Fold>,
    list: ListState,
    /// Tags to compare a release with, by the release's place.
    compare: Option<(usize, Entity<Picker>)>,
    focus: FocusHandle,
}

impl ReleasesPage {
    pub fn new(account: u64, repo: String, only: Option<String>, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(acc, key) if *acc == this.account && this.keys.contains(key) => this.reload(cx),
            Change::Image(_) => cx.notify(),
            // Rows of files come and go, so the heights change too.
            Change::Transfers => {
                this.list.remeasure();
                cx.notify();
            }
            _ => {}
        })
        .detach();

        let mut this = Self {
            account,
            repo,
            only,
            keys: HashSet::new(),
            latest: None,
            releases: vec![],
            blocks: vec![],
            rows: vec![],
            folds: HashSet::new(),
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            compare: None,
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(FRESH, cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.want(wants::repository(&self.repo), FRESH, cx);
        self.want(wants::releases(&self.repo), max_age, cx);
        self.want(wants::tags(&self.repo), FRESH, cx);
        if let Some(tag) = self.only.clone() {
            self.want(releases::release(&self.repo, &tag), max_age, cx);
        }
    }

    /// All releases, or the one this page is about. An old one isn't among the first, and a draft
    /// is nowhere else.
    fn read(&mut self, cx: &App) -> Option<Vec<Release>> {
        let store = &hub(cx).read(cx).store;
        let all = store.list::<Release>(self.account, &wants::releases(&self.repo).key()).ok().flatten();
        self.latest = all.iter().flatten().find(|r| !r.draft && !r.prerelease).map(|r| r.id);
        let Some(tag) = &self.only else { return all };
        let one = store.page_as(self.account, &releases::release(&self.repo, tag).key()).ok().flatten();
        let known = all.into_iter().flatten().find(|r| r.tag_name == *tag);
        Some(vec![known.or(one)?])
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(list) = self.read(cx) {
            let blocks: Vec<Vec<Block>> = list
                .iter()
                .map(|r| {
                    if let Some(html) = &r.body_html
                        && !html.is_empty()
                    {
                        render::html::parse(html)
                    } else if let Some(body) = &r.body
                        && !body.is_empty()
                    {
                        render::html::parse(&format!("<p>{}</p>", body.replace('&', "&amp;").replace('<', "&lt;")))
                    } else {
                        vec![]
                    }
                })
                .collect();
            let mut rows = Vec::new();
            for (i, b) in blocks.iter().enumerate() {
                rows.push(ReleaseRow::Head(i));
                for j in 0..b.len() {
                    rows.push(ReleaseRow::Block(i, j));
                }
                rows.push(ReleaseRow::Assets(i));
            }
            self.releases = list;
            self.blocks = blocks;
            // Something changed in a release: whoever reads it stays where they are.
            if rows.len() == self.rows.len() {
                self.list.remeasure();
            } else {
                self.list.reset(rows.len());
            }
            self.rows = rows;
            if self.only.is_some()
                && let Some(id) = self.releases.first().map(|r| r.id).filter(|id| *id > 0)
            {
                let want = releases::reactions(&self.repo, id);
                if !self.keys.contains(&want.key()) {
                    self.want(want, FRESH, cx);
                }
            }
        } else if self.only.is_some() {
            // Deleted meanwhile.
            self.releases.clear();
        }
        cx.notify();
    }

    fn place(&self) -> Route {
        match self.only.clone() {
            Some(tag) => Route::Release { repo: self.repo.clone(), tag },
            None => Route::Releases(self.repo.clone()),
        }
    }

    fn top(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let (account, repo) = (self.account, self.repo.clone());
        if self.only.is_some() {
            let back = leads_to(div().id("all-releases"), account, Route::Releases(repo));
            let back = back.text_color(color(cx.palette().fg_link)).child("All releases");
            return page_row(window, hstack(0.).child(back)).flex_none().pt(px(16.)).pb(px(8.));
        }
        let new = self.offers(None, cx).into_iter().next().map(|o| {
            Button::new(o.key).primary().label(o.name).on_click(
                cx.listener(move |this, e: &ClickEvent, w, cx| this.take(&o, e.modifiers().secondary(cx), w, cx)),
            )
        });
        releases_or_tags(account, &repo, false, new, window)
    }

    fn title(&self, i: usize, title: String, cx: &App) -> AnyElement {
        let text = strong(title).text_size(px(24.)).line_height(px(32.));
        if self.only.is_some() {
            return text.flex_initial().min_w_0().into_any_element();
        }
        let to = Route::Release { repo: self.repo.clone(), tag: self.releases[i].tag_name.clone() };
        let link = leads_to(div().id(("release", i)), self.account, to);
        let link = link.hover(|s| s.text_color(color(cx.palette().fg_link)));
        link.flex_initial().min_w_0().child(text).into_any_element()
    }

    /// Compare for everybody, and the rest for who may change it.
    fn buttons(&self, i: usize, offers: Vec<Offer>, cx: &mut Context<Self>) -> Div {
        let mut row = hstack(8.).flex_none();
        for o in offers {
            if o.what == What::Tag {
                continue;
            }
            let compare = o.what == What::Compare;
            let button = Button::new((o.key, i))
                .small()
                .label(o.name.trim_end_matches('…'))
                .when(!compare, |b| b.icon(o.icon))
                .dropdown_caret(compare)
                .on_click(
                    cx.listener(move |this, e: &ClickEvent, w, cx| this.take(&o, e.modifiers().secondary(cx), w, cx)),
                );
            if compare {
                let open = self.compare.as_ref().filter(|(at, _)| *at == i).map(|(_, picker)| {
                    deferred(div().absolute().top(px(32.)).right_0().child(picker.clone())).with_priority(2)
                });
                row = row.child(div().relative().flex_none().child(button).children(open));
            } else {
                row = row.child(button);
            }
        }
        row
    }

    fn offers(&self, index: Option<usize>, cx: &App) -> Vec<Offer> {
        let mut all = vec![];
        let write = can_write(self.account, &self.repo, cx);
        let release = index.and_then(|i| self.releases.get(i));
        let mut add = |key, name, icon, what| {
            all.push(Offer {
                key,
                name,
                icon,
                what,
                index,
                target: release.map(|r| (r.id, r.tag_name.clone(), r.draft)),
            })
        };
        if let Some(r) = release {
            if !r.draft {
                add("compare", "Compare", Octicon::GitCompare, What::Compare);
                add("rel-tag", "Open tag", Octicon::Tag, What::Tag);
            }
            if write && !r.immutable && r.id != 0 {
                add("edit", "Edit", Octicon::Pencil, What::Edit);
                add("delete-release", "Delete…", Octicon::Trash, What::Delete);
            }
        } else if index.is_none() && self.only.is_none() && write {
            add("new-release", "New release", Octicon::Plus, What::New);
        }
        all
    }

    fn current(&self, o: &Offer, window: &mut Window, cx: &mut App) -> bool {
        use ui::WindowExt;
        if self.offers(o.index, cx).contains(o) {
            return true;
        }
        window.push_notification(ui::Notification::warning("This release command is no longer available."), cx);
        false
    }

    fn take(&mut self, o: &Offer, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.current(o, window, cx) {
            return;
        }
        let (account, repo) = (self.account, self.repo.clone());
        let route = match o.what {
            What::New => Route::EditRelease { repo, tag: None },
            What::Edit => Route::EditRelease { repo, tag: o.target.as_ref().map(|t| t.1.clone()) },
            What::Tag => Route::Code { repo, rev: o.target.as_ref().unwrap().1.clone(), path: String::new() },
            What::Compare => return self.open_compare(o.index.unwrap(), window, cx),
            What::Delete => {
                let (id, tag, draft) = o.target.clone().unwrap();
                let way = |with_tag| ReleaseChange::Delete { id, tag: tag.clone(), with_tag };
                let (text, ways) = if draft {
                    (
                        "The draft and its files go away. This can't be undone.".to_string(),
                        vec![("Delete draft", way(false))],
                    )
                } else {
                    let text = format!(
                        "Its notes and files go away. This can't be undone. The tag {tag} can stay: it marks a commit, and \
                     others may use it."
                    );
                    (text, vec![("Delete release and tag", way(true)), ("Delete release", way(false))])
                };

                let (view, offer) = (cx.weak_entity(), o.clone());
                return ask_checked(
                    format!("Delete the release {tag}?"),
                    text,
                    ways,
                    (account, repo),
                    window,
                    cx,
                    move |w, cx| view.update(cx, |this, cx| this.current(&offer, w, cx)).unwrap_or(false),
                );
            }
        };
        cx.defer(move |cx| hub(cx).clone().update(cx, |h, cx| h.open(account, route, background, cx)));
    }

    fn open_compare(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.compare.take().is_some_and(|(open, _)| open == i) {
            cx.notify();
            return;
        }
        let tag = self.releases[i].tag_name.clone();
        let tags = hub(cx).read(cx).store.list::<TagItem>(self.account, &wants::tags(&self.repo).key());
        let others = tags.ok().flatten().unwrap_or_default().into_iter().map(|t| t.name).filter(|t| *t != tag);
        let item = |name: String| PickerItem {
            id: name.clone(),
            title: name,
            detail: None,
            visual: PickerVisual::Icon(Octicon::Tag),
        };
        let items = others.map(item).collect();
        let picker = cx.new(|cx| Picker::new("Compare with", "Find a tag", false, items, vec![], window, cx));
        cx.subscribe(&picker, move |this, _, event: &PickerEvent, cx| {
            this.compare = None;
            if let PickerEvent::Close(chosen) = event
                && let Some(from) = chosen.first()
            {
                let route = Route::Compare { repo: this.repo.clone(), range: format!("{from}...{tag}") };
                let account = this.account;
                hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
            }
            cx.notify();
        })
        .detach();
        self.compare = Some((i, picker));
        cx.notify();
    }

    fn reactions(&self, release: &Release, cx: &App) -> Div {
        let p = cx.palette();
        let hub_now = hub(cx).read(cx);
        let (account, id) = (self.account, release.id);
        let me = hub_now.account(account).map(|a| a.login.clone()).unwrap_or_default();
        let all = hub_now.saved::<Vec<Value>>(account, &releases::reactions(&self.repo, id));
        let Some(all) = all else { return div() };
        let one = |(content, emoji, _): (&'static str, &'static str, _)| {
            let who = all.iter().filter(|r| r["content"] == content).filter_map(|r| r["user"]["login"].as_str());
            let who: Vec<_> = who.map(String::from).collect();
            let mine = who.contains(&me);
            let (repo, login) = (self.repo.clone(), me.clone());
            div()
                .id(content)
                .role(Role::Button)
                .aria_label(format!("React with {emoji}"))
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(26.))
                .px(px(8.))
                .rounded(px(13.))
                .border_1()
                .border_color(color(if mine { p.border_accent_emphasis } else { p.border_default }))
                .when(mine, |d| d.bg(color(p.bg_accent_muted)))
                .text_size(px(12.))
                .cursor_pointer()
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .when(!who.is_empty(), |d| {
                    let names = who.join(", ");
                    d.tooltip(move |w, cx| Tooltip::new(names.clone()).build(w, cx))
                })
                .child(emoji)
                .when(!who.is_empty(), |d| d.child(who.len().to_string()))
                .on_click(move |_, _, cx| {
                    let (content, login) = (content.to_string(), login.clone());
                    act(account, &repo, ReleaseChange::React { id, content, login, on: !mine }, cx);
                })
        };
        hstack(4.).flex_wrap().children(REACTIONS.into_iter().map(one))
    }

    fn row(&self, index: usize, now: i64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(index).copied() else { return div().into_any_element() };
        let p = cx.palette();
        let account = self.account;
        let inner = match row {
            ReleaseRow::Head(i) => {
                let r = &self.releases[i];
                let title = r.name.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| r.tag_name.clone());
                let when = r.published_at.as_deref().unwrap_or(&r.created_at);
                let when = match (r.draft, when) {
                    (_, "") => "just now".into(),
                    (true, when) => format!("drafted this {}", time::ago(when, now)),
                    (false, when) => format!("released {}", time::ago(when, now)),
                };
                let who = r.author.as_ref().map(|u| u.login.clone()).unwrap_or_default();
                let pic = r.author.as_ref().map(|u| u.avatar_url.clone()).unwrap_or_default();
                let offers = self.offers(Some(i), cx);
                let tag_offer = offers.iter().find(|o| o.what == What::Tag).cloned();
                vstack(8.)
                    .mt(px(if i == 0 { 8. } else { 0. }))
                    .px(px(16.))
                    .pt(px(16.))
                    .border_t_1()
                    .border_l_1()
                    .border_r_1()
                    .border_color(color(p.border_default))
                    .rounded_t(px(6.))
                    .child(
                        hstack(8.)
                            .child(self.title(i, title, cx))
                            .when(self.latest == Some(r.id) && !r.draft, |d| {
                                d.child(tag("Latest", p.fg_success, p.border_success_muted))
                            })
                            .when(r.prerelease, |d| {
                                d.child(tag("Pre-release", p.fg_attention, p.border_attention_muted))
                            })
                            .when(r.draft, |d| d.child(tag("Draft", p.fg_muted, p.border_default)))
                            .when(r.immutable, |d| {
                                d.child(
                                    div().id(("locked", i)).child(tag("Locked", p.fg_muted, p.border_default)).tooltip(
                                        |w, cx| {
                                            Tooltip::new("Nobody can change this release, its tag or its files")
                                                .build(w, cx)
                                        },
                                    ),
                                )
                            })
                            .child(div().flex_1())
                            .child(self.buttons(i, offers, cx)),
                    )
                    .child(
                        hstack(8.)
                            .pb(px(16.))
                            .border_b_1()
                            .border_color(color(p.border_muted))
                            .text_color(color(p.fg_muted))
                            .child(avatar(account, &pic, 20., cx))
                            .when(!who.is_empty(), |d| d.child(login(account, &who)))
                            .child(when)
                            .child("·")
                            .child(
                                hstack(4.)
                                    .id(("rel-tag", i))
                                    // The tag of a draft may not be there yet.
                                    .when_some(tag_offer, |d, o| {
                                        d.role(Role::Link)
                                            .aria_label(format!("Tag {}", r.tag_name))
                                            .cursor_pointer()
                                            .text_color(color(p.fg_link))
                                            .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                                                this.take(&o, e.modifiers().secondary(cx), w, cx)
                                            }))
                                    })
                                    .child(octicon(Octicon::Tag, p.fg_muted))
                                    .child(ui::RichText::plain(("rel-tag-text", i), i as u64, r.tag_name.clone())),
                            ),
                    )
                    .into_any_element()
            }
            ReleaseRow::Block(i, b) => {
                let Some(block) = self.blocks.get(i).and_then(|bs| bs.get(b)) else { return div().into_any_element() };
                let view = cx.weak_entity();
                let on_fold: OnFold = Rc::new(move |fold, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if !this.folds.remove(&fold) {
                            this.folds.insert(fold);
                        }
                        this.list.remeasure();
                        cx.notify();
                    });
                });
                let view = cx.weak_entity();
                let on_jump: OnJump = Rc::new(move |place, cx| {
                    let _ = view.update(cx, |this, cx| {
                        let Some(block) = this.blocks.get(i).and_then(|b| render::html::place_of(b, place)) else {
                            return;
                        };
                        let Some(row) = this.rows.iter().position(|row| *row == ReleaseRow::Block(i, block)) else {
                            return;
                        };
                        this.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.) });
                        cx.notify();
                    });
                });
                let room = page_room(window) - 34.;
                let mut draw = Draw::new(account, 100 + i as u64, &self.folds, on_fold, room)
                    .document()
                    .autolinks(crate::autolink::of(account, &self.repo, cx))
                    .jumps(on_jump)
                    .at(b, ((i as u64) << 16) | b as u64);
                div()
                    .id(("rel-block", (i << 16) | b))
                    .w_full()
                    .px(px(16.))
                    .pt(px(if b == 0 { 16. } else { 0. }))
                    .pb(px(16.))
                    .bg(color(p.bg_default))
                    .border_l_1()
                    .border_r_1()
                    .border_color(color(p.border_default))
                    .flex()
                    .flex_col()
                    .child(draw.block(block, Some(window), cx))
                    .into_any_element()
            }
            ReleaseRow::Assets(i) => {
                let release = &self.releases[i];
                let writable = can_write(account, &self.repo, cx);
                let files = Files { account, repo: &self.repo, release, at: i, writable }.draw(cx);
                let box_ = div()
                    .w_full()
                    .border_l_1()
                    .border_r_1()
                    .border_b_1()
                    .border_color(color(p.border_default))
                    .rounded_b(px(6.))
                    .overflow_hidden()
                    .min_h(px(8.))
                    .child(files);
                vstack(16.)
                    .pb(px(16.))
                    .child(box_)
                    .when(self.only.is_some() && !release.draft, |d| d.child(self.reactions(release, cx)))
                    .when(release.immutable && writable, |d| {
                        d.child(small_note(
                            "This release is locked. Nobody can change it, its tag or its files, so that everyone \
                             gets the same.",
                            cx,
                        ))
                    })
                    .into_any_element()
            }
        };

        div().id(("rel-row", index)).w_full().child(page_row(window, inner)).into_any_element()
    }
}

impl Focusable for ReleasesPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for ReleasesPage {
    fn actions(&self, cx: &mut Context<Self>) -> Vec<crate::PageAction> {
        self.offers(self.only.as_ref().map(|_| 0), cx)
            .into_iter()
            .map(|o| crate::page::action(o.key, o.name, o.icon, cx, move |this, w, cx| this.take(&o, false, w, cx)))
            .collect()
    }

    fn scroll_top(&self, _: &App) -> Option<Pixels> {
        Some(crate::bits::list_scroll_top(&self.list))
    }

    fn title(&self, _: &App) -> SharedString {
        self.place().title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        let what = self.only.as_deref().unwrap_or("Releases");
        format!("{} · {what}", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Tag, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(self.place())
    }
}

impl Render for ReleasesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let body: AnyElement = if self.releases.is_empty() {
            let key = match &self.only {
                Some(tag) => releases::release(&self.repo, tag).key(),
                None => wants::releases(&self.repo).key(),
            };
            let state = hub(cx).read(cx).engine.page_state(self.account, &key);
            let view = cx.weak_entity();
            state_box_outline(
                self.account,
                &state,
                "This repository has no releases.",
                Rc::new(move |cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.ask(0, cx);
                        cx.notify();
                    });
                }),
                (4, 112.),
                cx,
            )
        } else {
            let now = time::now();
            let view = cx.entity();
            let rows =
                list(self.list.clone(), move |i, window, cx| view.update(cx, |this, cx| this.row(i, now, window, cx)))
                    .size_full();
            let (view, account) = (cx.entity(), self.account);
            let between: TextBetween = Rc::new(move |from, to, cx| {
                let this = view.read(cx);
                let mut texts = vec![];
                for (i, blocks) in this.blocks.iter().enumerate() {
                    // Only this release's part of the way.
                    let (low, high) = ((i as u64) << 16, (i as u64) << 16 | blocks.len() as u64);
                    let (from, to) = (from.max(low << PART), to.min(high << PART));
                    if from < to {
                        texts.extend(text_between(from, to, cx, |at| {
                            let b = (at & 0xffff) as usize;
                            let draw =
                                Draw::new(account, 100 + i as u64, &this.folds, Rc::new(|_, _, _| {}), 0.).document();
                            Some((draw.at(b, at), blocks.get(b)?))
                        }));
                    }
                }
                texts
            });
            let rows = keep_selection("releases", between, rows);
            div().relative().flex_1().min_h_0().child(rows).child(Scrollbar::vertical(&self.list)).into_any_element()
        };

        div()
            .id("releases-page")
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
            .child(self.top(window, cx))
            .child(body)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    New,
    Tag,
    Compare,
    Edit,
    Delete,
}

/// A refreshed list can have a different release at the same index.
#[derive(Clone, PartialEq)]
struct Offer {
    key: &'static str,
    name: &'static str,
    icon: Octicon,
    what: What,
    index: Option<usize>,
    target: Option<(u64, String, bool)>,
}

#[cfg(test)]
mod offer_checks {
    use super::*;
    use crate::{
        Page,
        code::testing::{self, Opened},
    };
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn new_release_needs_push(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let store = cx.update(|cx| crate::hub(cx).read(cx).store.clone());
        store.save_page(1, &wants::repository("a/b").key(), r#"{"permissions":{"push":true}}"#, None, None).unwrap();
        let opened = std::rc::Rc::new(std::cell::Cell::new(0));
        let page = Opened::new(cx, |_, cx| ReleasesPage::new(1, "a/b".into(), None, cx));
        let command = page.update(cx, |p, _, cx| {
            let count = opened.clone();
            cx.subscribe(&crate::hub(cx).clone(), move |_, _, event: &crate::Open, _| {
                if matches!(event.place.route, Route::EditRelease { tag: None, .. }) {
                    count.set(count.get() + 1);
                }
            })
            .detach();
            p.actions(cx).pop().unwrap()
        });
        page.run(cx, &command);
        assert_eq!(opened.get(), 1);
        page.update(cx, |p, _, cx| {
            p.repo = "other/repo".into();
            assert!(p.actions(cx).is_empty());
        });
        page.run(cx, &command);
        assert_eq!(opened.get(), 1);
        assert_eq!(store.outbox(Some(1)).unwrap().len(), 0);
    }

    #[gpui_kit::test]
    fn release_commands_follow_the_tag(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let store = cx.update(|cx| crate::hub(cx).read(cx).store.clone());
        store.save_page(1, &wants::repository("a/b").key(), r#"{"permissions":{"push":true}}"#, None, None).unwrap();
        // In the store too: the page reads it again whenever a request ends.
        let save = |list: &str| store.save_page(1, &wants::releases("a/b").key(), list, None, None).unwrap();
        let page = Opened::new(cx, |_, cx| ReleasesPage::new(1, "a/b".into(), Some("v1".into()), cx));
        let opened = Rc::new(std::cell::Cell::new(0));
        let (tag, delete) = page.update(cx, |p, _, cx| {
            let count = opened.clone();
            cx.subscribe(&hub(cx).clone(), move |_, _, event: &crate::Open, _| {
                if matches!(&event.place.route,Route::Code{rev,..} if rev=="v1") {
                    count.set(count.get() + 1);
                }
            })
            .detach();
            save(r#"[{"id":4,"tag_name":"v1"}]"#);
            p.reload(cx);
            let mut commands = p.actions(cx);
            let delete = commands.remove(commands.iter().position(|a| a.id == "delete-release").unwrap());
            (commands.into_iter().find(|a| a.id == "rel-tag").unwrap(), delete)
        });
        page.run(cx, &tag);
        assert_eq!(opened.get(), 1);
        page.update(cx, |p, _, cx| {
            save(r#"[{"id":4,"tag_name":"v1","immutable":true}]"#);
            p.reload(cx);
            assert!(!p.actions(cx).iter().any(|a| a.id == "edit"));
            save(r#"[{"id":4,"tag_name":"v1","immutable":true,"draft":true}]"#);
            p.reload(cx);
            assert!(p.actions(cx).is_empty());
        });
        page.run(cx, &tag);
        page.run(cx, &delete);
        assert!(!page.asks(cx));
        assert_eq!(opened.get(), 1);
        assert_eq!(store.outbox(Some(1)).unwrap().len(), 0);
    }
}
