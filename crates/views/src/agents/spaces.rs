//! Copilot's spaces, the user's and those of their organizations, and the page that makes a new one.

use std::{collections::HashSet, rc::Rc};

use github::{
    models::User,
    spaces::{Space, Spaces},
};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState, Store};
use sync::{
    Action, Priority, Want, agents, repos as people,
    spaces::{self as wants, Owner, Settings, SpaceChange},
};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, Scrollbar, color, octicon, time};

use super::{
    Leave, Next, OpenTask, Previous, Refresh, Start, known_without, later, none_key,
    space_form::{SpaceForm, SpaceFormEvent, roles},
};
use crate::{
    Page, Route,
    bits::{EMPTY_LIST, heading, hstack, list_box, page_column, row_height, strong, tag, vstack},
    code::state_box,
    hub, refused,
    repos::{small_note, trouble},
};

const HEAD_HEIGHT: f32 = 49.;

/// Where Oxel remembers that there is no Copilot to have spaces.
const NONE: Option<&str> = Some("#spaces");

/// The user, then their organizations as far as they are known.
pub fn owners(account: u64, cx: &App) -> Vec<Owner> {
    let hub = hub(cx).read(cx);
    let me = hub.account(account).map(|a| Owner { login: a.login.clone(), org: false });
    let orgs = hub.saved::<Vec<User>>(account, &people::my_orgs());
    let orgs = orgs.iter().flat_map(|all| all.iter()).map(|o| Owner { login: o.login.clone(), org: true });
    me.into_iter().chain(orgs).collect()
}

/// Whose space it is. An address doesn't tell an organization from a person, so this is `None`
/// until the user's organizations are known.
pub fn owner(account: u64, login: &str, cx: &App) -> Option<Owner> {
    let known = owners(account, cx).into_iter().find(|o| o.login.eq_ignore_ascii_case(login));
    let state = hub(cx).read(cx).engine.page_state(account, &people::my_orgs().key());
    let all_known = state.error.is_some() || hub(cx).read(cx).saved::<Vec<User>>(account, &people::my_orgs()).is_some();
    known.or_else(|| all_known.then(|| Owner { login: login.into(), org: false }))
}

/// The changes of spaces that wait or were refused.
pub fn outbox(store: &Store, account: u64) -> Vec<(OutboxEntry, Owner, SpaceChange)> {
    let all = store.outbox(Some(account)).unwrap_or_default().into_iter();
    all.filter_map(|entry| match serde_json::from_str(&entry.action).ok()? {
        Action::Space { owner, change } => Some((entry, owner, change)),
        _ => None,
    })
    .collect()
}

/// What didn't happen, in front of the reason.
pub fn label(change: &SpaceChange) -> &'static str {
    match change {
        SpaceChange::Create(_) => "Space not created",
        SpaceChange::Set { .. } => "Space not changed",
        SpaceChange::Delete { .. } => "Space not deleted",
        SpaceChange::Add { .. } => "Not added to the space",
        SpaceChange::SetText { .. } => "Text not changed",
        SpaceChange::Remove { .. } => "Not removed from the space",
    }
}

pub fn act(account: u64, owner: &Owner, change: SpaceChange, cx: &App) -> Option<u64> {
    hub(cx).read(cx).engine.create(account, Action::Space { owner: owner.clone(), change }).ok()
}

/// Who can use a space, in a word or two.
pub fn role_name(role: &str, org: bool) -> Option<&'static str> {
    roles(org).iter().find(|(id, ..)| *id == role).map(|(_, name, _)| *name)
}

pub struct SpacesPage {
    account: u64,
    keys: HashSet<String>,
    all: Vec<(Owner, Space)>,
    /// Organizations that kept theirs, and why.
    kept: Vec<String>,
    refused: Vec<(OutboxEntry, String)>,
    selected: Option<(Owner, u64)>,
    without: bool,
    list: ListState,
    focus: FocusHandle,
}

impl SpacesPage {
    pub fn new(account: u64, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => {
                if *key == people::my_orgs().key() {
                    this.ask(15, cx);
                }
                this.reload(cx);
            }
            Change::Outbox(account) | Change::Status(account) if *account == this.account => this.reload(cx),
            _ => {}
        })
        .detach();
        let mut this = Self {
            account,
            keys: HashSet::new(),
            all: vec![],
            kept: vec![],
            refused: vec![],
            selected: None,
            without: known_without(&hub.read(cx).store, account, NONE),
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(15, cx);
        this
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        if self.without {
            return;
        }
        self.want(people::my_orgs(), 600, cx);
        for owner in owners(self.account, cx) {
            self.want(wants::list(&owner), max_age, cx);
        }
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let owners = owners(self.account, cx);
        let hub = hub(cx).read(cx);
        let mut all = vec![];
        let (mut kept, mut no) = (vec![], !owners.is_empty());
        for owner in owners {
            let want = wants::list(&owner);
            let error = hub.engine.page_state(self.account, &want.key()).error;
            no &= error.as_deref().is_some_and(agents::no_copilot);
            // An organization without Copilot says "not found" or refuses, which is nobody's news.
            if let Some(error) = error.filter(|e| owner.org && !agents::no_copilot(e)) {
                kept.push(format!("The spaces of {} are missing: {}.", owner.login, refused::why(&error)));
            }
            let theirs = hub.saved::<Spaces>(self.account, &want);
            all.extend(theirs.iter().flat_map(|a| &a.spaces).map(|space| (owner.clone(), space.clone())));
        }
        all.sort_by(|(_, a), (_, b)| b.updated_at.cmp(&a.updated_at));
        (self.all, self.kept) = (all, kept);
        let failed = outbox(&hub.store, self.account).into_iter();
        let failed = failed.filter(|(entry, ..)| entry.state == OutboxState::Failed);
        self.refused = failed.map(|(entry, _, change)| (entry, label(&change).to_string())).collect();
        if no && !self.without {
            let _ = hub.store.set_setting(&none_key(self.account, NONE), &time::now());
        }
        self.without |= no;
        if self.list.item_count() != self.all.len() {
            self.list.splice(0..self.list.item_count(), self.all.len());
        }
        cx.notify();
    }

    fn ask_again(&mut self, cx: &mut Context<Self>) {
        let _ = hub(cx).read(cx).store.forget_setting(&none_key(self.account, NONE));
        self.without = false;
        self.ask(0, cx);
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(last) = self.all.len().checked_sub(1) else { return };
        let is_selected = |(owner, space): &(Owner, Space)| {
            self.selected.as_ref().is_some_and(|(o, n)| o == owner && *n == space.number)
        };
        let next = self.all.iter().position(is_selected).map_or(0, |i| i.saturating_add_signed(by).min(last));
        let (owner, space) = &self.all[next];
        self.selected = Some((owner.clone(), space.number));
        self.list.scroll_to_reveal_item(next);
        cx.notify();
    }

    fn open(&self, route: Route, background: bool, cx: &mut App) {
        let account = self.account;
        hub(cx).clone().update(cx, |h, cx| h.open(account, route, background, cx));
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some((owner, space)) = self.all.get(index) else { return div().into_any_element() };
        let id = (owner.clone(), space.number);
        let selected = self.selected.as_ref() == Some(&id);
        let to = Route::Space { owner: owner.login.clone(), number: space.number };
        let about = [owner.login.as_str(), space.description.trim()];
        let about: Vec<_> = about.into_iter().filter(|text| !text.is_empty()).collect();
        let who = role_name(&space.base_role, owner.org);
        hstack(12.)
            .id(("space", index))
            .role(Role::Link)
            .aria_label(space.title().to_string())
            .aria_selected(selected)
            .w_full()
            .h(row_height(64., 46., cx))
            .px(px(16.))
            .when(index + 1 < self.all.len(), |d| d.border_b_1().border_color(color(p.border_muted)))
            .cursor_pointer()
            .when(selected, |d| d.bg(color(p.control_transparent_bg_selected)))
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                this.selected = Some(id.clone());
                this.open(to.clone(), e.modifiers().secondary(cx), cx);
            }))
            .child(octicon(Octicon::Stack, p.fg_muted))
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(space.title().to_string()))
                    .child(div().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(about.join(" · "))),
            )
            .children(who.map(|who| tag(who, p.fg_muted, p.border_default)))
            .child(
                small_note(time::ago(&space.updated_at, time::now()), cx)
                    .flex_none()
                    .w(px(time::column(96.)))
                    .text_right(),
            )
            .into_any_element()
    }

    fn nothing_here(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        vstack(12.)
            .flex_1()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(octicon(Octicon::Stack, p.fg_muted).size(px(24.)))
            .child(div().text_color(color(p.fg_muted)).child("Spaces need Copilot, which this account doesn't have."))
            .child(
                Button::new("ask-again")
                    .small()
                    .label("Check again")
                    .on_click(cx.listener(|this, _, _, cx| this.ask_again(cx))),
            )
            .into_any_element()
    }
}

impl Focusable for SpacesPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for SpacesPage {
    fn title(&self, _: &App) -> SharedString {
        Route::Spaces.title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        "Copilot · Spaces".into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Stack, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Spaces)
    }
}

impl Render for SpacesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let content: AnyElement =
            if self.without {
                self.nothing_here(cx)
            } else {
                let body: AnyElement = if self.all.is_empty() {
                    let engine = &hub(cx).read(cx).engine;
                    let states = owners(self.account, cx).into_iter().rev();
                    let states = states.map(|owner| engine.page_state(self.account, &wants::list(&owner).key()));
                    // The user's own answer counts, unless another one is still on its way.
                    let state = states.reduce(|all, own| if all.loading { all } else { own }).unwrap_or_default();
                    let view = cx.weak_entity();
                    let retry = Rc::new(move |cx: &mut App| {
                        let _ = view.update(cx, |this, cx| {
                            this.ask(0, cx);
                            cx.notify();
                        });
                    });
                    let empty = "No spaces yet. A space holds the code, issues and notes that Copilot answers from.";
                    state_box(self.account, &state, empty, retry, cx)
                } else {
                    let view = cx.entity();
                    let rows = list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, cx)));
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(rows.size_full())
                        .child(Scrollbar::vertical(&self.list))
                        .into_any_element()
                };
                let height = match self.all.len() {
                    0 => EMPTY_LIST,
                    n => f32::from(row_height(64., 46., cx)) * n as f32,
                };
                let count = match self.all.len() {
                    1 => "1 space".to_string(),
                    n => format!("{n} spaces"),
                };
                let head = hstack(4.)
                    .flex_none()
                    .h(px(HEAD_HEIGHT))
                    .px(px(16.))
                    .bg(color(p.bg_muted))
                    .border_b_1()
                    .border_color(color(p.border_default))
                    .child(strong(count));
                page_column(window)
                    .flex_1()
                    .min_h_0()
                    .py(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        hstack(8.)
                            .flex_none()
                            .child(heading("Spaces"))
                            .child(div().flex_1())
                            .child(Button::new("to-tasks").icon(Octicon::Agent).label("Tasks").on_click(
                                cx.listener(|this, _, _, cx| this.open(Route::Agents { repo: None }, false, cx)),
                            ))
                            .child(
                                Button::new("new-space")
                                    .primary()
                                    .label("New space")
                                    .on_click(cx.listener(|this, _, _, cx| this.open(Route::NewSpace, false, cx))),
                            ),
                    )
                    .children(refused::banners(&self.refused, cx).map(|d| d.flex_none()))
                    .child(list_box(HEAD_HEIGHT + height, p).child(head).child(body))
                    .children(self.kept.iter().map(|why| small_note(why.clone(), cx).flex_none()))
                    .into_any_element()
            };
        div()
            .id("spaces-page")
            .key_context("Agents")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &OpenTask, _, cx| {
                if let Some((owner, number)) = this.selected.clone() {
                    this.open(Route::Space { owner: owner.login, number }, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .child(content)
    }
}

/// The page for a new space. What is typed is kept until GitHub has it.
pub struct NewSpacePage {
    account: u64,
    form: Entity<SpaceForm>,
    /// The change on its way, and what GitHub had against the last one.
    sent: Option<u64>,
    refused: Option<OutboxEntry>,
    save: Option<Task<()>>,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

type Draft = (Owner, Settings);

fn draft_key(account: u64) -> String {
    format!("space-draft:{account}")
}

impl NewSpacePage {
    pub fn new(account: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Outbox(account) if *account == this.account => this.look_at_outbox(cx),
            Change::Page(account, key) if *account == this.account && *key == people::my_orgs().key() => {
                this.list_owners(cx);
            }
            _ => {}
        })
        .detach();
        let store = hub.read(cx).store.clone();
        hub.read(cx).engine.want(account, people::my_orgs(), Priority::Now, 600);
        let waiting = outbox(&store, account).into_iter().rev().find_map(|(entry, owner, change)| match change {
            SpaceChange::Create(settings) => Some((entry, (owner, settings))),
            _ => None,
        });
        let draft: Option<Draft> = store.setting(&draft_key(account)).ok().flatten();
        let (entry, draft) = waiting.map_or((None, draft), |(entry, draft)| (Some(entry), Some(draft)));
        let (owner, settings) = draft.unwrap_or_else(|| {
            let me = owners(account, cx).into_iter().next();
            (me.unwrap_or(Owner { login: String::new(), org: false }), Settings::default())
        });
        let form = cx.new(|cx| SpaceForm::new(true, owner, &settings, window, cx));
        cx.subscribe(&form, |this, _, event: &SpaceFormEvent, cx| match event {
            SpaceFormEvent::Changed => this.keep(cx),
            SpaceFormEvent::Save => this.create(cx),
            SpaceFormEvent::Cancel => {
                this.forget(cx);
                this.leave(cx);
            }
        })
        .detach();
        let mut this = Self {
            account,
            form,
            sent: None,
            refused: None,
            save: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        this.list_owners(cx);
        match entry {
            Some(entry) if entry.state == OutboxState::Failed => this.refused = Some(entry),
            Some(entry) => {
                this.sent = Some(entry.id as u64);
                this.busy(true, cx);
            }
            None => {}
        }
        this
    }

    fn list_owners(&mut self, cx: &mut Context<Self>) {
        let all = owners(self.account, cx);
        self.form.update(cx, |form, cx| {
            form.owners = all;
            cx.notify();
        });
    }

    fn busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.form.update(cx, |form, cx| {
            form.busy = busy;
            cx.notify();
        });
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        self.save = Some(later(std::time::Duration::from_millis(350), cx, |this, cx| {
            let form = this.form.read(cx);
            let draft: Draft = (form.owner.clone(), form.draft(cx));
            let _ = hub(cx).read(cx).store.set_setting(&draft_key(this.account), &draft);
        }));
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        self.save = None;
        let hub = hub(cx).read(cx);
        let _ = hub.store.forget_setting(&draft_key(self.account));
        if let Some(entry) = self.refused.take() {
            let _ = hub.engine.discard(&entry);
        }
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        if self.sent.is_some() {
            return;
        }
        let form = self.form.read(cx);
        let (owner, settings) = (form.owner.clone(), form.draft(cx));
        // The new try takes the place of the refused one.
        self.forget(cx);
        self.sent = act(self.account, &owner, SpaceChange::Create(settings), cx);
        self.busy(self.sent.is_some(), cx);
        cx.notify();
    }

    fn look_at_outbox(&mut self, cx: &mut Context<Self>) {
        let Some(sent) = self.sent else { return };
        let all = outbox(&hub(cx).read(cx).store, self.account);
        match all.into_iter().map(|(entry, ..)| entry).find(|entry| entry.id as u64 == sent) {
            Some(entry) if entry.state == OutboxState::Failed => {
                (self.sent, self.refused) = (None, Some(entry));
                self.busy(false, cx);
                self.scroll.set_offset(point(px(0.), px(0.)));
            }
            Some(_) => {}
            None => {
                self.sent = None;
                self.leave(cx);
            }
        }
        cx.notify();
    }

    fn leave(&self, cx: &mut Context<Self>) {
        let account = self.account;
        hub(cx).clone().update(cx, |h, cx| h.open(account, Route::Spaces, false, cx));
    }
}

impl Focusable for NewSpacePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for NewSpacePage {
    fn title(&self, _: &App) -> SharedString {
        Route::NewSpace.title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        "Copilot · New space".into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Stack, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::NewSpace)
    }
}

impl Render for NewSpacePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let refused = self.refused.as_ref().map(|entry| {
            let why = refused::why(entry.error.as_deref().unwrap_or_default());
            trouble(format!("Space not created: {why}."), cx)
        });
        let about = "Copilot answers from what is in a space. You add that once the space is there.";
        let inner = vstack(24.)
            .max_w(px(768.))
            .child(vstack(4.).child(heading("New space")).child(small_note(about, cx)))
            .children(refused)
            .child(self.form.clone());
        div()
            .id("new-space-page")
            .key_context("Agents")
            .track_focus(&self.focus)
            .track_scroll(&self.scroll)
            .size_full()
            .overflow_y_scroll()
            .bg(color(cx.palette().bg_default))
            .on_action(cx.listener(|this, _: &Start, _, cx| this.form.update(cx, |form, cx| form.save(cx))))
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.focus.clone().focus(window, cx)))
            .child(page_column(window).py(px(24.)).child(inner))
    }
}
