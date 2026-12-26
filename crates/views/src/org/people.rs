//! The People tab of an organization.

use std::{collections::HashSet, rc::Rc};

use github::{
    models::User,
    orgs::{Face, Invitation, Member, OrgAnswer},
};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{PageState, Priority, Want, orgs as wants};
use ui::{
    ActiveLook, Button, DropdownMenu, Input, InputEvent, InputState, Octicon, PopupMenuItem, Scrollbar, Selectable,
    color, octicon, time,
};

use super::{FRESH, Paged, end_row, face_row, line, note, some};
use crate::{
    bits::{hstack, strong, tag, vstack},
    code::state_box,
    hub,
    sign_in::SignInAgain,
};

const SCOPE: &str = "admin:org";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shown {
    Members,
    Outside,
    Invited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Filter {
    /// Only owners, or only those who aren't.
    pub owner: Option<bool>,
    pub two_factor: Option<bool>,
}

/// Whether a member is in what was asked for. Something GitHub didn't tell is never taken for a no.
pub(super) fn matches(member: &Member, words: &str, filter: Filter) -> bool {
    let name = member.node.name.as_deref().unwrap_or_default().to_lowercase();
    let login = member.node.login.to_lowercase();
    words.to_lowercase().split_whitespace().all(|w| name.contains(w) || login.contains(w))
        && filter.owner.is_none_or(|owner| member.role.as_deref().is_some_and(|r| (r == "ADMIN") == owner))
        && filter.two_factor.is_none_or(|on| member.has_two_factor_enabled == Some(on))
}

pub struct OrgPeople {
    account: u64,
    org: String,
    pub(super) members: Paged<Member>,
    /// The signed-in user owns the organization.
    pub(super) owner: bool,
    pub(super) member: bool,
    /// Who shows the membership, once all of them are known.
    public: Option<HashSet<String>>,
    pub(super) outside: Option<Vec<User>>,
    pub(super) invited: Option<Vec<Invitation>>,
    pub(super) shown: Shown,
    pub(super) filter: Filter,
    pub(super) words: Entity<InputState>,
    /// Which members are shown.
    pub(super) rows: Vec<usize>,
    list: ListState,
}

impl OrgPeople {
    pub fn new(account: u64, org: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.owns(key) => this.reload(cx),
            Change::Image(_) | Change::Status(..) => cx.notify(),
            _ => {}
        })
        .detach();
        let words = cx.new(|cx| InputState::new(window, cx).placeholder("Find a member…"));
        cx.subscribe(&words, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.arrange(cx);
            }
        })
        .detach();
        let of = org.clone();
        let members = Paged::new(
            account,
            |a| a.organization.as_ref().map(|o| &o.members_with_role),
            move |after| wants::members(&of, after),
        );
        let mut this = Self {
            account,
            org,
            members,
            owner: false,
            member: false,
            public: None,
            outside: None,
            invited: None,
            shown: Shown::Members,
            filter: Filter::default(),
            words,
            rows: vec![],
            list: ListState::new(0, ListAlignment::Top, px(600.)),
        };
        this.refresh(FRESH, cx);
        this.reload(cx);
        this
    }

    pub fn refresh(&self, max_age: u64, cx: &App) {
        self.members.ask(max_age, cx);
        self.ask(wants::public_members(&self.org), max_age, cx);
        if self.shown != Shown::Members {
            self.ask(self.want(), max_age, cx);
        }
    }

    pub fn focus_words(&self, window: &mut Window, cx: &mut App) {
        self.words.read(cx).focus_handle(cx).focus(window, cx);
    }

    fn ask(&self, want: Want, max_age: u64, cx: &App) {
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    /// What the list in front comes from, when it isn't the members.
    fn want(&self) -> Want {
        match self.shown {
            Shown::Invited => wants::invitations(&self.org),
            _ => wants::outside_collaborators(&self.org),
        }
    }

    fn owns(&self, key: &str) -> bool {
        // Later pages of such a list have a number behind the key.
        let of = |want: Want| key.split('#').next() == Some(want.key().as_str());
        self.members.owns(key)
            || of(wants::public_members(&self.org))
            || of(wants::outside_collaborators(&self.org))
            || of(wants::invitations(&self.org))
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.members.read(cx);
        let hub = hub(cx).read(cx);
        if let Some(answer) = hub.saved::<OrgAnswer>(self.account, &wants::members(&self.org, None))
            && let Some(org) = &answer.organization
        {
            (self.owner, self.member) = (org.viewer_can_administer, org.viewer_is_a_member);
        }
        let store = &hub.store;
        let public = store.list_so_far::<User>(self.account, &wants::public_members(&self.org).key()).ok().flatten();
        self.public = public
            .filter(|(_, whole)| *whole)
            .map(|(all, _)| all.into_iter().map(|u| u.login.to_lowercase()).collect());
        self.outside = store.list(self.account, &wants::outside_collaborators(&self.org).key()).ok().flatten();
        self.invited = store.list(self.account, &wants::invitations(&self.org).key()).ok().flatten();
        self.arrange(cx);
    }

    pub(super) fn arrange(&mut self, cx: &mut Context<Self>) {
        let words = self.words.read(cx).value().to_string();
        let members = self.members.items.iter().enumerate();
        self.rows = members.filter(|(_, m)| matches(m, &words, self.filter)).map(|(i, _)| i).collect();
        let count = match self.shown {
            Shown::Members => self.rows.len() + usize::from(self.members.next.is_some()),
            Shown::Outside => self.outside.as_ref().map_or(0, Vec::len),
            Shown::Invited => self.invited.as_ref().map_or(0, Vec::len),
        };
        if count != self.list.item_count() {
            self.list.splice(0..self.list.item_count(), count);
        }
        self.list.remeasure();
        cx.notify();
    }

    pub(super) fn show(&mut self, shown: Shown, cx: &mut Context<Self>) {
        self.shown = shown;
        self.list.reset(0);
        if shown != Shown::Members && !self.lacks_scope(cx) {
            self.ask(self.want(), FRESH, cx);
        }
        self.arrange(cx);
    }

    /// GitHub tells about invitations only with a permission no sign-in asks for by itself.
    fn lacks_scope(&self, cx: &App) -> bool {
        self.shown == Shown::Invited && hub(cx).read(cx).engine.has_scope(self.account, SCOPE) != Some(true)
    }

    fn row(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        match self.shown {
            Shown::Members => {
                let Some(member) = self.rows.get(i).and_then(|i| self.members.items.get(*i)) else {
                    let view = cx.weak_entity();
                    cx.defer(move |cx| {
                        let _ = view.update(cx, |this, cx| {
                            if this.members.more(cx) {
                                this.arrange(cx);
                            }
                        });
                    });
                    return end_row(self.account, &self.members.state(cx), cx);
                };
                let muted = |text: &'static str| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text);
                let mut end = vec![];
                if member.has_two_factor_enabled == Some(false) {
                    end.push(tag("Two-factor off", p.fg_attention, p.border_default).into_any_element());
                }
                if self.member
                    && let Some(public) = &self.public
                {
                    let shown = public.contains(&member.node.login.to_lowercase());
                    end.push(muted(if shown { "Public" } else { "Private" }).w(px(56.)).into_any_element());
                }
                if let Some(role) = &member.role {
                    let word = if role == "ADMIN" { "Owner" } else { "Member" };
                    end.push(muted(word).w(px(64.)).into_any_element());
                }
                face_row(self.account, ("member", i).into(), &member.node, end, cx)
            }
            Shown::Outside => {
                let Some(user) = self.outside.as_ref().and_then(|all| all.get(i)) else {
                    return div().into_any_element();
                };
                let face = Face { login: user.login.clone(), name: None, avatar_url: user.avatar_url.clone() };
                face_row(self.account, ("outside", i).into(), &face, vec![], cx)
            }
            Shown::Invited => {
                let Some(asked) = self.invited.as_ref().and_then(|all| all.get(i)) else {
                    return div().into_any_element();
                };
                let who = some(&asked.login).or_else(|| some(&asked.email)).unwrap_or_else(|| "Someone".into());
                let role = match asked.role.as_str() {
                    "admin" => "as an owner",
                    "billing_manager" => "as a billing manager",
                    _ => "as a member",
                };
                let by = asked.inviter.as_ref().map(|u| format!(" by {}", u.login)).unwrap_or_default();
                let when = Some(&asked.created_at).filter(|t| !t.is_empty()).map(|t| time::ago(t, time::now()));
                let about = format!("Invited {role}{by}{}", when.map(|t| format!(" · {t}")).unwrap_or_default());
                line(cx)
                    .child(octicon(Octicon::Mail, p.fg_muted))
                    .child(div().flex_1().min_w_0().truncate().child(strong(who)))
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(about))
                    .into_any_element()
            }
        }
    }

    fn menu(
        &self,
        id: &'static str,
        label: &'static str,
        options: [(Option<bool>, &'static str); 3],
        now: Option<bool>,
        set: fn(&mut Filter, Option<bool>),
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        Button::new(id).label(label).dropdown_caret(true).dropdown_menu(move |mut menu, _, _| {
            for (value, name) in options {
                let view = view.clone();
                menu = menu.item(PopupMenuItem::new(name).checked(value == now).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        set(&mut this.filter, value);
                        this.arrange(cx);
                    });
                }));
            }
            menu
        })
    }

    fn bar(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let kinds =
            [(Shown::Members, "Members"), (Shown::Outside, "Outside collaborators"), (Shown::Invited, "Invitations")];
        let switch = kinds.map(|(kind, name)| {
            Button::new(name).label(name).selected(self.shown == kind).on_click(cx.listener(move |this, _, _, cx| {
                this.show(kind, cx);
            }))
        });
        let members = self.shown == Shown::Members;
        let roles = self.members.items.iter().any(|m| m.role.is_some());
        let two_factor = self.members.items.iter().any(|m| m.has_two_factor_enabled.is_some());
        vstack(8.).flex_none().pt(px(24.)).pb(px(16.)).when(self.owner, |d| d.child(hstack(8.).children(switch))).when(
            members,
            |d| {
                let field =
                    Input::new(&self.words).prefix(octicon(Octicon::Search, p.fg_muted)).aria_label("Find a member");
                let row = hstack(8.).child(div().flex_1().min_w_0().child(field));
                let row = row.when(roles, |d| {
                    let options = [(None, "Everyone"), (Some(true), "Owners"), (Some(false), "Members")];
                    d.child(self.menu("role", "Role", options, self.filter.owner, |f, v| f.owner = v, cx))
                });
                d.child(row.when(two_factor, |d| {
                    let options = [(None, "Everyone"), (Some(true), "On"), (Some(false), "Off")];
                    d.child(self.menu(
                        "2fa",
                        "Two-factor",
                        options,
                        self.filter.two_factor,
                        |f, v| f.two_factor = v,
                        cx,
                    ))
                }))
            },
        )
    }

    /// The list isn't whole, so a search may miss someone.
    fn notes(&self, cx: &App) -> Option<Div> {
        if self.shown != Shown::Members || !self.members.loaded {
            return None;
        }
        let searching = !self.words.read(cx).value().trim().is_empty() || self.filter != Filter::default();
        if searching && self.members.next.is_some() {
            let (here, all) = (self.members.items.len(), self.members.total);
            let of = all.map(|n| format!(" of {n}")).unwrap_or_default();
            return Some(note(Octicon::Info, format!("Searched the {here}{of} members loaded so far."), cx));
        }
        let outside = !self.member;
        outside.then(|| note(Octicon::Info, "Only people who show their membership are listed.", cx))
    }
}

impl Render for OrgPeople {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let page = vstack(0.).size_full().min_h_0().child(self.bar(cx));
        if self.lacks_scope(cx) {
            let account = self.account;
            return page.child(
                vstack(12.)
                    .items_start()
                    .child("GitHub shows invitations only to apps that may manage your organizations. It asks you for that when you sign in again.")
                    .child(Button::new("org-permission").label("Sign in again").on_click(move |_, window, cx| {
                        let ask = SignInAgain { account: Some(account), add: vec![SCOPE.into()], give_up: vec![] };
                        window.dispatch_action(Box::new(ask), cx);
                    })),
            );
        }
        let (loaded, says) = match self.shown {
            Shown::Members if self.members.items.is_empty() => (self.members.loaded, "No public members."),
            Shown::Members => (true, "Nobody matches."),
            Shown::Outside => (self.outside.is_some(), "No outside collaborators."),
            Shown::Invited => (self.invited.is_some(), "No open invitations."),
        };
        if self.list.item_count() == 0 {
            let mut state = match self.shown {
                Shown::Members => self.members.state(cx),
                _ => hub(cx).read(cx).engine.page_state(self.account, &self.want().key()),
            };
            if loaded {
                state = PageState::default();
            } else {
                state.loading |= state.error.is_none() && !self.members.hidden;
            }
            let view = cx.weak_entity();
            let again = Rc::new(move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| this.refresh(0, cx));
            });
            return page.child(state_box(self.account, &state, says, again, cx));
        }
        let view = cx.entity();
        let rows = list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, cx))).size_full();
        page.children(self.notes(cx)).child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .border_t_1()
                .border_color(color(p.border_default))
                .child(rows)
                .child(Scrollbar::vertical(&self.list)),
        )
    }
}
