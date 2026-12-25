//! Invitations as cards above the inbox. An answer can't be taken back, so each one asks first, and
//! `sync::invitations` sends it once.

use std::collections::{HashMap, HashSet};

use gpui_kit::{prelude::*, *};
use sync::{
    Priority,
    invitations::{self, Answer, Outcome, Sent, ToOrg, ToRepo},
};
use ui::{ActiveLook, Button, ButtonVariant, ButtonVariants, Disableable, Octicon, WindowExt, color, octicon, time};

use super::{Id, InboxView};
use crate::{
    Gap, avatar,
    bits::{hstack, vstack},
    hub,
};

/// How long the lists are good for while the inbox has news, and otherwise.
const FRESH: u64 = 60;
const OLD: u64 = 600;

#[derive(Default)]
pub(super) struct Invitations {
    cards: Vec<Card>,
    /// Being answered right now.
    busy: HashSet<Id>,
    /// What GitHub said to an answer.
    said: HashMap<Id, String>,
    /// The one that a notification led to.
    pointed: Option<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Card {
    account: u64,
    /// Accepting it, and declining it where GitHub lets others do that.
    accept: Answer,
    decline: Option<Answer>,
    /// A repository or an organization.
    place: String,
    title: String,
    detail: String,
    avatar: String,
    web: String,
    expired: bool,
    /// An answer went out, and nobody knows whether it arrived.
    unsure: bool,
}

impl Card {
    fn id(&self) -> Id {
        (self.account, self.accept.invitation())
    }
}

fn role(name: &str) -> &'static str {
    match name {
        "admin" => "You get full control of it, its settings included.",
        "maintain" => "You can manage it, but not its dangerous settings.",
        "write" => "You can push to it.",
        "triage" => "You can manage its issues and pull requests, but not push.",
        _ => "You can read it.",
    }
}

/// What still waits for an answer. `sent` holds the answers from before.
fn cards(account: u64, repos: Vec<ToRepo>, orgs: Vec<ToOrg>, sent: &HashMap<String, Sent>) -> Vec<Card> {
    let repos = repos.into_iter().map(|i| {
        let from = i.inviter.as_ref().map_or("Somebody".to_string(), |u| u.login.clone());
        let name = i.repository.full_name;
        let mut detail = if i.expired {
            "This invitation ran out. Ask for a new one.".to_string()
        } else {
            role(&i.permissions).to_string()
        };
        if !i.created_at.is_empty() {
            detail = format!("{detail} Sent {}.", time::ago(&i.created_at, time::now()));
        }
        Card {
            account,
            accept: Answer::AcceptRepo(i.id),
            decline: Some(Answer::DeclineRepo(i.id)),
            title: format!("{from} invites you to work on {name}"),
            detail,
            avatar: i.inviter.map(|u| u.avatar_url).unwrap_or_default(),
            web: format!("https://github.com/{name}/invitations"),
            place: name,
            expired: i.expired,
            unsure: false,
        }
    });
    let orgs = orgs.into_iter().map(|i| {
        let name = i.organization.login;
        let as_what = if i.role == "admin" { "an owner" } else { "a member" };
        Card {
            account,
            accept: Answer::AcceptOrg(name.clone()),
            decline: None,
            title: format!("{name} invites you to join the organization"),
            detail: format!("You become {as_what}. Who invites you, and declining, is only on github.com."),
            avatar: i.organization.avatar_url,
            web: format!("https://github.com/orgs/{name}/invitation"),
            place: name,
            expired: false,
            unsure: false,
        }
    });
    let waiting = repos.chain(orgs).filter_map(|mut card| {
        match sent.get(&card.accept.invitation()) {
            Some(Sent::Done) => return None,
            Some(Sent::Unsure) => card.unsure = true,
            None => {}
        }
        Some(card)
    });
    waiting.collect()
}

fn accounts(cx: &App) -> Vec<u64> {
    let hub = hub(cx).read(cx);
    hub.accounts.iter().map(|a| a.id).filter(|id| hub.scope.is_none_or(|only| only == *id)).collect()
}

impl InboxView {
    /// Whether a saved page is one of the lists.
    pub(super) fn is_invitations(key: &str) -> bool {
        key == invitations::to_repos().key() || key == invitations::to_orgs().key()
    }

    /// Reads the saved lists.
    pub(super) fn load_invitations(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        let mut all = vec![];
        for account in accounts(cx) {
            let repos = hub.store.list(account, &invitations::to_repos().key()).ok().flatten().unwrap_or_default();
            let orgs: Option<Vec<ToOrg>> = hub.store.list(account, &invitations::to_orgs().key()).ok().flatten();
            if let Some(orgs) = &orgs {
                hub.engine.forget_old_answers(account, orgs);
            }
            let sent = hub.engine.answered_invitations(account);
            all.extend(cards(account, repos, orgs.unwrap_or_default(), &sent));
        }
        self.invitations.cards = all;
        cx.notify();
    }

    /// Asks GitHub for the lists. `asked` is the user's own refresh.
    pub(super) fn fetch_invitations(&self, news: bool, asked: bool, cx: &App) {
        let hub = hub(cx).read(cx);
        let age = if asked {
            0
        } else if news {
            FRESH
        } else {
            OLD
        };
        for account in accounts(cx) {
            for want in [invitations::to_repos(), invitations::to_orgs()] {
                // One that failed waits for the user, or every change of the inbox would ask again.
                if asked || hub.engine.page_state(account, &want.key()).error.is_none() {
                    hub.engine.want(account, want, Priority::Background, age);
                }
            }
        }
    }

    /// Finds out about answers that got no clear reply, such as those from before a restart.
    pub(super) fn settle_invitations(&mut self, cx: &mut Context<Self>) {
        for account in accounts(cx) {
            let settled = hub(cx).read(cx).engine.settle_invitations(account);
            cx.spawn(async move |this, cx| {
                let _ = settled.recv().await;
                let _ = this.update(cx, |this, cx| this.load_invitations(cx));
            })
            .detach();
        }
    }

    /// Shows the card that a notification is about, if there is one.
    pub(super) fn point_at_invitation(&mut self, account: u64, repo: &str, title: &str) -> bool {
        let about = |c: &&Card| c.account == account && (c.place == repo || title.contains(&c.place));
        self.invitations.pointed = self.invitations.cards.iter().find(about).map(Card::id);
        self.invitations.pointed.is_some()
    }

    fn ask_invitation(&mut self, card: &Card, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        let accepts = answer == card.accept;
        let title = match accepts {
            true => format!("Accept the invitation to {}?", card.place),
            false => format!("Decline the invitation to {}?", card.place),
        };
        let words = match (accepts, &card.decline) {
            (true, Some(_)) => format!("{} You can leave it again later.", role_of(card)),
            (true, None) => "You become part of the organization. You can leave it again later.".into(),
            (false, _) => "Whoever invited you has to do it again if you change your mind.".into(),
        };
        let (view, id) = (cx.weak_entity(), card.id());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, id, answer) = (view.clone(), id.clone(), answer.clone());
            dialog
                .title(title.clone())
                .description(words.clone())
                .show_cancel(true)
                .ok_text(if accepts { "Accept invitation" } else { "Decline invitation" })
                .ok_variant(if accepts { ButtonVariant::Primary } else { ButtonVariant::Danger })
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.answer_invitation(id.clone(), answer.clone(), cx));
                    true
                })
        });
    }

    fn answer_invitation(&mut self, id: Id, answer: Answer, cx: &mut Context<Self>) {
        if !self.invitations.busy.insert(id.clone()) {
            return;
        }
        self.invitations.said.remove(&id);
        let outcome = hub(cx).read(cx).engine.answer_invitation(id.0, answer);
        cx.spawn(async move |this, cx| {
            let outcome = outcome.recv().await.unwrap_or(Outcome::Unknown);
            let _ = this.update(cx, |this, cx| {
                this.invitations.busy.remove(&id);
                let said = match outcome {
                    Outcome::Refused(why) => Some(format!("{}.", crate::refused::why(&why))),
                    Outcome::NotDone => Some("GitHub didn't get your answer. You can answer again.".into()),
                    Outcome::Done | Outcome::Already | Outcome::Unknown => None,
                };
                if let Some(said) = said {
                    this.invitations.said.insert(id, said);
                }
                this.load_invitations(cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn invitation_cards(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.invitations.cards.is_empty() {
            return None;
        }
        let cards: Vec<_> =
            self.invitations.cards.iter().enumerate().map(|(i, card)| self.invitation(i, card, cx)).collect();
        // Many of them leave room for the inbox.
        Some(vstack(8.).id("invitations").flex_none().max_h(px(260.)).overflow_y_scroll().children(cards))
    }

    fn invitation(&self, index: usize, card: &Card, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let id = card.id();
        let busy = self.invitations.busy.contains(&id);
        let several = accounts(cx).len() > 1;
        let owner = hub(cx).read(cx).account(card.account).map(|a| a.login.clone()).filter(|_| several);
        let detail = match (busy, card.unsure) {
            (true, _) => "Sending your answer…".to_string(),
            (_, true) => "GitHub didn't say whether it got your answer.".into(),
            _ => card.detail.clone(),
        };
        let detail = owner.map_or(detail.clone(), |login| format!("{detail} For {login}."));
        let button = |name: &'static str, answer: &Answer, cx: &mut Context<Self>| {
            let (card, answer) = (card.clone(), answer.clone());
            Button::new((name, index)).small().label(name).disabled(busy).on_click(
                cx.listener(move |this, _, window, cx| this.ask_invitation(&card, answer.clone(), window, cx)),
            )
        };
        let web = card.web.clone();
        let in_browser = Button::new(("invitation-web", index))
            .small()
            .label("Open on GitHub")
            .on_click(move |_, _, cx| crate::leave(&web, Gap::Invitations, cx));
        let said = self.invitations.said.get(&id);
        let mut buttons = hstack(8.).flex_none();
        if card.unsure && !busy {
            let check = Button::new(("check-invitation", index)).small().label("Check again");
            buttons = buttons.child(check.on_click(cx.listener(|this, _, _, cx| this.settle_invitations(cx))));
        } else if !card.expired {
            buttons = buttons.child(button("Accept", &card.accept, cx).primary());
            if let Some(decline) = &card.decline {
                buttons = buttons.child(button("Decline", decline, cx));
            }
        }
        if card.decline.is_none() || card.expired || said.is_some() || card.unsure && !busy {
            buttons = buttons.child(in_browser);
        }
        let pointed = self.invitations.pointed.as_ref() == Some(&id);
        hstack(12.)
            .flex_none()
            .flex_wrap()
            .px(px(16.))
            .py(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(if pointed { p.border_accent_emphasis } else { p.border_default }))
            .bg(color(p.bg_muted))
            .child(if card.avatar.is_empty() {
                octicon(Octicon::Mail, p.fg_muted).into_any_element()
            } else {
                avatar(card.account, &card.avatar, 32., cx)
            })
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w(px(200.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(card.title.clone()))
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(detail))
                    .children(
                        said.map(|said| div().text_size(px(12.)).text_color(color(p.fg_danger)).child(said.clone())),
                    ),
            )
            .child(buttons)
    }
}

/// What accepting gives, without when it was sent.
fn role_of(card: &Card) -> &str {
    card.detail.split_once(" Sent ").map_or(&*card.detail, |(role, _)| role)
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn answered_invitations_leave_and_unsure_ones_say_so() {
        let repos: Vec<ToRepo> = serde_json::from_value(serde_json::json!([
            { "id": 1, "repository": { "full_name": "o/a" }, "permissions": "write", "inviter": { "login": "ada" } },
            { "id": 2, "repository": { "full_name": "o/b" }, "expired": true },
            { "id": 3, "repository": { "full_name": "o/c" } },
        ]))
        .unwrap();
        let orgs: Vec<ToOrg> =
            serde_json::from_value(serde_json::json!([{ "role": "admin", "organization": { "login": "Moon" } }]))
                .unwrap();
        let sent = HashMap::from([("repo:3".to_string(), Sent::Done), ("org:moon".to_string(), Sent::Unsure)]);
        let cards = cards(1, repos, orgs, &sent);
        assert_eq!(cards.iter().map(|c| &*c.place).collect::<Vec<_>>(), ["o/a", "o/b", "Moon"]);
        assert_eq!(cards[0].title, "ada invites you to work on o/a");
        assert_eq!(role_of(&cards[0]), "You can push to it.");
        assert!(cards[1].expired && cards[2].unsure && cards[2].decline.is_none());
    }
}
