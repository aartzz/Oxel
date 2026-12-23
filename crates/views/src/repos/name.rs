//! Whose a new repository is and what it's called, with a look whether the name is free.

use std::time::Duration;

use github::models::{Repository, User};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, code, repos::clean_name};
use ui::{
    ActiveLook, Button, DropdownMenu, Input, InputEvent, InputState, Octicon, PopupMenuItem, Spinner, color, octicon,
};

use super::{field_label, small_note};
use crate::{bits::hstack, bits::vstack, hub, picture};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Owner {
    pub login: String,
    pub avatar: String,
    pub org: bool,
}

pub enum NameEvent {
    Change,
    Enter,
}

#[derive(Debug, Clone, PartialEq)]
enum Free {
    /// Nothing to look up yet, or no way to.
    Unknown,
    Looking,
    Yes,
    No,
}

pub struct RepoName {
    account: u64,
    owners: Vec<Owner>,
    owner: Owner,
    /// Who should be the owner as soon as the list has them.
    wanted: Option<String>,
    /// Whose it can't be: nobody forks their own repository to themselves.
    never: Option<String>,
    input: Entity<InputState>,
    /// The name GitHub was asked about.
    asked: Option<String>,
    look: Option<Task<()>>,
    refused: Option<String>,
}

impl EventEmitter<NameEvent> for RepoName {}

impl RepoName {
    pub fn new(
        account: u64,
        wanted: Option<String>,
        never: Option<String>,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = name.to_string();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Change => this.changed(cx),
            InputEvent::PressEnter { .. } => cx.emit(NameEvent::Enter),
            _ => {}
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account => {
                if *key == sync::repos::my_orgs().key() {
                    this.list_owners(cx);
                    cx.emit(NameEvent::Change);
                }
                cx.notify();
            }
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();
        hub(cx).read(cx).engine.want(account, sync::repos::my_orgs(), Priority::Now, 10 * 60);
        let mut this = Self {
            account,
            owners: vec![],
            owner: Owner::default(),
            wanted,
            never,
            input,
            asked: None,
            look: None,
            refused: None,
        };
        this.list_owners(cx);
        this.changed(cx);
        this
    }

    fn list_owners(&mut self, cx: &App) {
        let hub = hub(cx).read(cx);
        let me = hub.account(self.account);
        let me = me.map(|a| Owner { login: a.login.clone(), avatar: a.avatar_url.clone(), org: false });
        let orgs = hub.saved::<Vec<User>>(self.account, &sync::repos::my_orgs()).unwrap_or_default();
        let orgs = orgs.iter().map(|o| Owner { login: o.login.clone(), avatar: o.avatar_url.clone(), org: true });
        let never = self.never.as_deref().unwrap_or_default();
        self.owners = me.into_iter().chain(orgs).filter(|o| !o.login.eq_ignore_ascii_case(never)).collect();
        let find = |login: &str| self.owners.iter().find(|o| o.login.eq_ignore_ascii_case(login)).cloned();
        if let Some(owner) = self.wanted.as_deref().and_then(find) {
            self.owner = owner;
            self.wanted = None;
        } else if find(&self.owner.login).is_none() {
            self.owner = self.owners.first().cloned().unwrap_or_default();
        }
    }

    pub fn owner(&self) -> &Owner {
        &self.owner
    }

    /// The name as GitHub will write it.
    pub fn name(&self, cx: &App) -> String {
        clean_name(&self.input.read(cx).value())
    }

    pub fn full(&self, cx: &App) -> String {
        format!("{}/{}", self.owner.login, self.name(cx))
    }

    pub fn set_name(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = name.to_string();
        self.input.update(cx, |input, cx| input.set_value(name, window, cx));
        self.changed(cx);
    }

    /// GitHub's reason against this owner and name, which counts until one of them changes.
    pub fn refuse(&mut self, why: String, cx: &mut Context<Self>) {
        self.refused = Some(why);
        cx.notify();
    }

    /// Something GitHub refused was changed, such as public or private.
    pub fn forgive(&mut self, cx: &mut Context<Self>) {
        self.refused = None;
        cx.notify();
    }

    /// Whether it's worth trying.
    pub fn is_ready(&self, cx: &App) -> bool {
        !self.owner.login.is_empty() && !self.name(cx).is_empty() && self.free(cx) != Free::No
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.refused = None;
        self.asked = None;
        self.look = None;
        if !self.name(cx).is_empty() && !self.owner.login.is_empty() {
            self.look = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                let _ = this.update(cx, |this, cx| {
                    let full = this.full(cx);
                    hub(cx).read(cx).engine.want(this.account, code::repository(&full), Priority::Now, 0);
                    this.asked = Some(full);
                    cx.notify();
                });
            }));
        }
        cx.emit(NameEvent::Change);
        cx.notify();
    }

    fn free(&self, cx: &App) -> Free {
        let full = self.full(cx);
        if self.asked.as_ref() != Some(&full) {
            return if self.look.is_some() { Free::Looking } else { Free::Unknown };
        }
        let (want, hub) = (code::repository(&full), hub(cx).read(cx));
        let state = hub.engine.page_state(self.account, &want.key());
        match state.error {
            _ if state.loading => Free::Looking,
            Some(e) if e.to_lowercase().contains("not found") => Free::Yes,
            Some(_) => Free::Unknown,
            // The old name of a repository that moved leads to it, but can be used again.
            None => match hub.saved::<Repository>(self.account, &want) {
                Some(repo) if repo.full_name.eq_ignore_ascii_case(&full) => Free::No,
                Some(_) => Free::Yes,
                None => Free::Unknown,
            },
        }
    }

    fn note(&self, cx: &App) -> AnyElement {
        let p = cx.palette();
        let line = |icon, tint: u32, text: String| {
            hstack(4.)
                .text_size(px(12.))
                .text_color(color(tint))
                .child(octicon(icon, tint).size(px(12.)))
                .child(div().min_w_0().child(text))
                .into_any_element()
        };
        let name = self.name(cx);
        if let Some(why) = &self.refused {
            return line(Octicon::AlertFill, p.fg_danger, why.clone());
        }
        let turned = (name != self.input.read(cx).value().trim()).then(|| format!(" It will be called {name}."));
        let turned = turned.unwrap_or_default();
        match self.free(cx) {
            _ if name.is_empty() => small_note("Short names are easy to remember.", cx).into_any_element(),
            Free::Looking => {
                let text = small_note(format!("Looking whether {name} is free…{turned}"), cx);
                hstack(4.).child(Spinner::new()).child(text).into_any_element()
            }
            Free::Yes => line(Octicon::CheckCircleFill, p.fg_success, {
                let text = if turned.is_empty() { "is available" } else { "is what it will be called, and available" };
                format!("{name} {text}.")
            }),
            Free::No => {
                let text = format!("{} already has a repository called {name}.", self.owner.login);
                line(Octicon::AlertFill, p.fg_danger, text)
            }
            Free::Unknown => small_note(turned.trim().to_string(), cx).into_any_element(),
        }
    }
}

impl Focusable for RepoName {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Render for RepoName {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let (owners, current, view) = (self.owners.clone(), self.owner.login.clone(), cx.weak_entity());
        let owner = Button::new("owner")
            .accessibility_label(format!("Owner: {current}"))
            .child(picture(self.account, &self.owner.avatar, 20., if self.owner.org { 5. } else { 10. }, cx))
            .child(div().max_w(px(180.)).truncate().child(current.clone()))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for owner in &owners {
                    let (view, owner) = (view.clone(), owner.clone());
                    let item = PopupMenuItem::new(owner.login.clone()).checked(owner.login == current);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.owner = owner.clone();
                            this.wanted = None;
                            this.changed(cx);
                        });
                    }));
                }
                menu
            });
        let name = vstack(6.).flex_1().min_w_0().max_w(px(360.)).child(field_label("Repository name", true, cx));
        vstack(6.)
            .child(
                hstack(8.)
                    .items_end()
                    .child(vstack(6.).flex_none().child(field_label("Owner", true, cx)).child(owner))
                    .child(div().h(px(32.)).flex().items_center().text_color(color(p.fg_muted)).child("/"))
                    .child(name.child(Input::new(&self.input).aria_label("Repository name"))),
            )
            .child(div().min_h(px(18.)).child(self.note(cx)))
    }
}
