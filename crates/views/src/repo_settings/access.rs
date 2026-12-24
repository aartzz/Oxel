//! People and teams who can get into a repository, and invitations that wait.

use github::access::{Collaborator, RepoInvitation, TeamAccess};
use gpui_kit::{prelude::*, *};
use sync::{
    Want, code, editing,
    repo_settings::{SettingChange, invitations, people},
};
use ui::{
    Button, ButtonVariants, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon, PopupMenuItem, WindowExt,
};

use super::{
    form::{self, Form, pick, row},
    meta,
};
use crate::{
    bits::{hstack, vstack},
    hub,
    insights::{Part, Tries, card, missing, scrolled, start},
    repos::small_note,
};

const ROLES: [(&str, &str); 5] =
    [("read", "Read"), ("triage", "Triage"), ("write", "Write"), ("maintain", "Maintain"), ("admin", "Admin")];

/// The place of a role in `ROLES`. GitHub has two names for some.
fn place_of(role: &str) -> Option<usize> {
    let role = match role {
        "pull" => "read",
        "push" => "write",
        other => other,
    };
    ROLES.iter().position(|(id, _)| *id == role)
}

/// Who is meant by "mona", "@mona" or "acme/design", with a role.
fn invited(typed: &str, repo: &str, role: &str) -> Option<SettingChange> {
    let name = typed.trim().trim_start_matches('@');
    let fine = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
    let role = Some(role.to_string());
    match name.split_once('/') {
        Some((org, slug)) if repo.split('/').next().is_some_and(|o| o.eq_ignore_ascii_case(org)) && fine(slug) => {
            Some(SettingChange::Team { slug: slug.to_lowercase(), role })
        }
        None if fine(name) => Some(SettingChange::Person { login: name.into(), role }),
        _ => None,
    }
}

pub(super) struct Access {
    account: u64,
    repo: String,
    form: Entity<Form>,
    /// Who to look for in the lists, or to invite.
    who: Entity<InputState>,
    role: usize,
    tries: Tries,
}

impl Access {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| Form::new(account, repo.clone(), cx));
        cx.observe(&form, |_, _, cx| cx.notify()).detach();
        let who = cx.new(|cx| InputState::new(window, cx).placeholder("Find somebody, or invite them"));
        cx.subscribe(&who, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let mut this = Self { account, repo, form, who, role: 0, tries: Tries::default() };
        start(&mut this, cx);
        this
    }

    fn is_org(&self, cx: &App) -> bool {
        meta(self.account, &self.repo, cx).is_some_and(|meta| meta.owner.kind == "Organization")
    }

    fn matches(&self, name: &str, cx: &App) -> bool {
        let typed = self.who.read(cx).value().trim().trim_start_matches('@').to_lowercase();
        let typed = typed.rsplit('/').next().unwrap_or_default();
        name.to_lowercase().contains(typed)
    }

    /// Said when a list has nothing to show, because of what is typed or by itself.
    fn nothing(&self, shown: usize, none: &'static str, cx: &App) -> Option<Div> {
        let typed = self.who.read(cx).value();
        let words = match typed.trim() {
            "" => none.to_string(),
            typed => format!("Nothing here matches “{typed}”."),
        };
        (shown == 0).then(|| small_note(words, cx).pt(px(12.)))
    }

    /// A person, team or invitation, with a role to choose and a way to take it away.
    fn entry(
        &self,
        (name, about): (String, String),
        role: &str,
        fixed: bool,
        change: impl Fn(Option<String>) -> SettingChange,
        cx: &App,
    ) -> Div {
        let options = ROLES.map(|(id, words)| (words.into(), change(Some(id.into()))));
        let (away, form, org) = (change(None), self.form.clone(), self.is_org(cx));
        let who = name.clone();
        row(
            &self.form,
            name,
            about,
            &change(None),
            |locked| {
                let choose = org.then(|| {
                    pick(format!("Role of {who}"), place_of(role), options.into(), locked || fixed, form.clone())
                });
                let label = SharedString::from(format!("Remove {who}"));
                let remove = Button::new(label.clone()).icon(Octicon::Trash).ghost().accessibility_label(label);
                let remove = remove.disabled(locked || fixed).on_click(move |_, window, cx| {
                    ask_away(who.clone(), away.clone(), form.clone(), window, cx);
                });
                hstack(8.).flex_none().children(choose).child(remove).into_any_element()
            },
            cx,
        )
    }

    fn invite(&self, cx: &mut Context<Self>) -> Div {
        let org = self.is_org(cx);
        // In a person's repository everybody who is invited can write.
        let role = if org { ROLES[self.role].0 } else { "write" };
        let change = invited(&self.who.read(cx).value(), &self.repo, role);
        let (view, now) = (cx.weak_entity(), self.role);
        let roles = org.then(|| {
            Button::new("invite-role")
                .accessibility_label(format!("Role: {}", ROLES[now].1))
                .label(ROLES[now].1)
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for (i, (_, words)) in ROLES.into_iter().enumerate() {
                        let view = view.clone();
                        menu = menu.item(PopupMenuItem::new(words).checked(i == now).on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.role = i;
                                cx.notify();
                            });
                        }));
                    }
                    menu
                })
        });
        let status = change.as_ref().map(|change| self.form.read(cx).status(change));
        let form = self.form.clone();
        let add =
            Button::new("invite").primary().label("Invite").disabled(change.is_none()).on_click(move |_, _, cx| {
                if let Some(change) = change.clone() {
                    form.update(cx, |form, cx| form.send(change, cx));
                }
            });
        let about = if org { "A login such as mona, or a team such as acme/design." } else { "A login such as mona." };
        card("Add people", about, cx).child(
            hstack(8.)
                .child(div().flex_1().min_w_0().child(Input::new(&self.who).aria_label("Find or invite somebody")))
                .children(status.and_then(|status| form::progress(&status, cx)))
                .children(roles)
                .child(add),
        )
    }
}

fn ask_away(who: String, change: SettingChange, form: Entity<Form>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, _| {
        let (form, change) = (form.clone(), change.clone());
        let yes = Button::new("away-yes").danger().label("Remove").on_click(move |_, window, cx| {
            form.update(cx, |form, cx| form.send(change.clone(), cx));
            window.close_dialog(cx);
        });
        let no = Button::new("away-no").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx));
        let words = "They lose this way into the repository. Their forks of a private repository are deleted.";
        let inner = vstack(16.).py(px(8.)).child(words).child(hstack(8.).justify_end().child(no).child(yes));
        dialog.title(format!("Remove {who}?")).w(px(480.)).child(inner)
    });
}

impl Part for Access {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, cx: &App) -> Vec<Want> {
        let mut all = vec![code::repository(&self.repo), people(&self.repo), invitations(&self.repo)];
        all.extend(self.is_org(cx).then(|| editing::teams(&self.repo)));
        all
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Access {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (account, repo) = (self.account, self.repo.clone());
        let hub = hub(cx).read(cx);
        let there = hub.saved::<Vec<Collaborator>>(account, &people(&repo));
        let teams = hub.saved::<Vec<TeamAccess>>(account, &editing::teams(&repo));
        let waiting = hub.saved::<Vec<RepoInvitation>>(account, &invitations(&repo));
        let owner = repo.split('/').next().unwrap_or_default().to_string();

        let sees = meta(account, &repo, cx).map(|meta| match meta.visibility.as_str() {
            "public" => "This repository is public. Everybody can see it, and the people below can do more.",
            "internal" => "Everybody in the enterprise can see this repository, and the people below can do more.",
            _ => "This repository is private. Only the people below can see it, and owners of the organization if it has one.",
        });
        let mut all = vstack(24.).children(sees).child(self.invite(cx));

        // Someone who was refused has no row of their own yet.
        let listed = |login: &str| there.iter().any(|l| l.iter().any(|p| p.login.eq_ignore_ascii_case(login)));
        let has_team = |slug: &str| teams.iter().any(|l| l.iter().any(|t| t.slug == slug));
        let refused = self.form.read(cx).refused().filter(|(_, change)| match change {
            SettingChange::Person { login, .. } => !listed(login),
            SettingChange::Team { slug, .. } => !has_team(slug),
            _ => false,
        });
        let refused: Vec<_> = refused
            .map(|old| {
                let who = match &old.1 {
                    SettingChange::Person { login, .. } => login.clone(),
                    SettingChange::Team { slug, .. } => slug.clone(),
                    _ => String::new(),
                };
                vstack(4.).child(crate::bits::strong(who)).child(form::refusal(&self.form, old, cx))
            })
            .collect();
        all = all.children(refused);

        if let Some(teams) = teams.filter(|teams| self.is_org(cx) && !teams.is_empty()) {
            let rows = teams.iter().filter(|t| self.matches(&t.slug, cx)).map(|t| {
                let slug = t.slug.clone();
                let change = move |role| SettingChange::Team { slug: slug.clone(), role };
                // A team that the whole organization brings along can't be changed here.
                let fixed = t.access_source.as_deref().is_some_and(|from| from != "direct");
                self.entry(
                    (t.name.clone(), t.description.clone().unwrap_or_default()),
                    &t.permission,
                    fixed,
                    change,
                    cx,
                )
            });
            let rows: Vec<_> = rows.collect();
            all = all.child(
                card("Teams", "Everybody in a team has its role.", cx)
                    .children(self.nothing(rows.len(), "", cx))
                    .children(rows),
            );
        }
        all = match there {
            Some(there) => {
                let rows = there.iter().filter(|p| self.matches(&p.login, cx)).map(|p| {
                    let login = p.login.clone();
                    let change = move |role| SettingChange::Person { login: login.clone(), role };
                    let owns = p.login.eq_ignore_ascii_case(&owner);
                    let about = if owns { "Owner" } else { "" };
                    self.entry((p.login.clone(), about.into()), &p.role_name, owns, change, cx)
                });
                let rows: Vec<_> = rows.collect();
                all.child(
                    card("People", "Those with a role of their own, without members of teams.", cx)
                        .children(self.nothing(rows.len(), "Nobody has a role of their own.", cx))
                        .children(rows),
                )
            }
            None => all.child(missing(self, &people(&repo), "Nobody has a role of their own.", cx)),
        };
        if let Some(waiting) = waiting.filter(|waiting| !waiting.is_empty()) {
            let rows = waiting.iter().map(|i| {
                let id = i.id;
                let name = i.invitee.as_ref().map_or("Somebody".into(), |u| u.login.clone());
                let about = if i.expired {
                    "The invitation ran out. Remove it and invite them again."
                } else {
                    "Hasn't answered yet."
                };
                let change = move |role| SettingChange::Invitation { id, role };
                self.entry((name, about.into()), &i.permissions, i.expired, change, cx)
            });
            let rows: Vec<_> = rows.collect();
            all = all.child(card("Invitations", "People who were asked.", cx).children(rows));
        }
        scrolled("access-settings", all)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn people_and_teams_are_told_apart() {
        let read = || Some("read".to_string());
        let ask = |typed| invited(typed, "acme/rocket", "read");
        assert_eq!(ask(" @mona "), Some(SettingChange::Person { login: "mona".into(), role: read() }));
        assert_eq!(ask("@acme/Design"), Some(SettingChange::Team { slug: "design".into(), role: read() }));
        assert_eq!((ask("other/design"), ask(""), ask("a b")), (None, None, None));
        assert_eq!((place_of("push"), place_of("custom")), (Some(2), None));
    }
}
