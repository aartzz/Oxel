//! Webhooks: GitHub calls an address when something happens here. The list, and one of them.
//!
//! An address can hold a token of its own, so it shows as a whole only in the field where it's
//! changed. The secret leaves its field when it's sent, and GitHub never says what it is.

use github::hooks::{Delivery, Hook};
use gpui_kit::{prelude::*, *};
use sync::{
    Want,
    automation::{Change, Hidden},
    hooks::{self, HookChange, Secret, Setup},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Checkbox, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon,
    PopupMenuItem, Switch, color, octicon, time,
};

use super::{
    delivery::Opened,
    direct::{Sends, Sent, send},
    environments::field,
    events::EVENTS,
    rules::confirm,
    values::{ask, renew},
};
use crate::{
    Route,
    bits::{hstack, leads_to, strong, tag, vstack},
    hub,
    insights::{Part, Tries, card, missing, scrolled, start},
    repos::{small_note, trouble},
    route::SettingsTab,
};

/// The host and at most a harmless start of the path. Slack's and Discord's addresses are passwords.
fn short_address(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    // A name and password can stand before the host.
    let host = host.rsplit('@').next().unwrap_or(host);
    let (first, more) = path.split_once('/').unwrap_or((path, ""));
    let plain = first.len() <= 16 && first.chars().all(|c| c.is_ascii_lowercase() || c == '-' || c == '_');
    let hidden = !more.is_empty() || url.contains(['?', '#']);
    match (path.is_empty(), plain) {
        (true, _) if hidden => format!("{host}/…"),
        (true, _) => host.into(),
        (false, true) if hidden => format!("{host}/{first}/…"),
        (false, true) => format!("{host}/{first}"),
        (false, false) => format!("{host}/…"),
    }
}

/// What is wrong with an address, before GitHub says it.
fn address_trouble(url: &str) -> Option<&'static str> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
    let host = rest.and_then(|rest| rest.split(['/', '?', '#']).next()).unwrap_or_default();
    let bad = host.is_empty() || url.contains(char::is_whitespace);
    bad.then_some("An address that starts with https://, without spaces.")
}

fn event_label(name: &str) -> String {
    let known = EVENTS.iter().find(|(event, ..)| *event == name);
    known.map_or_else(|| name.replace('_', " "), |(_, label, _)| (*label).into())
}

fn event_words(events: &[String]) -> String {
    match events {
        [] => "No events".into(),
        [one] if one == "*" => "Everything".into(),
        [a] => event_label(a),
        [a, b] => format!("{} and {}", event_label(a), event_label(b)),
        [a, b, more @ ..] => format!("{}, {} and {} more", event_label(a), event_label(b), more.len()),
    }
}

/// What is different, with whether it opens something. An address isn't repeated here.
fn differences(before: &Setup, after: &Setup) -> Vec<(String, bool)> {
    let mut all = vec![];
    if before.url != after.url {
        all.push(("GitHub sends to another address".into(), false));
    }
    if before.json != after.json {
        all.push((format!("Sent as {}", if after.json { "JSON" } else { "a form" }), false));
    }
    match (before.checks_tls, after.checks_tls) {
        (true, false) => all.push(("The certificate of the server isn't checked any more".into(), true)),
        (false, true) => all.push(("The certificate of the server is checked".into(), false)),
        _ => {}
    }
    if before.active != after.active {
        all.push((if after.active { "Turned on" } else { "Turned off" }.into(), false));
    }
    if before.events != after.events {
        all.push((format!("Sent for: {}", event_words(&after.events)), false));
    }
    all
}

const NO_CHECK: &str = "Without the check anybody between GitHub and the server can pretend to be the server, read what \
                        is sent, and change it. That includes content of a private repository.";

const NO_SECRET: &str = "Without a secret the server can't tell GitHub's calls from anybody else's. Whoever knows the \
                         address can send it made-up events.";

fn open(account: u64, route: Route, cx: &mut App) {
    hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
}

fn ask_away(account: u64, repo: &str, hook: &Hook, window: &mut Window, cx: &mut App) {
    let lines = vec![
        "GitHub stops calling this address at once, and its deliveries can't be seen any more.".into(),
        "To undo this, the webhook has to be added again, with its secret.".into(),
    ];
    let change = Change::Hook { repo: repo.into(), change: HookChange::Drop(hook.id) };
    let route = Route::RepoSettings { repo: repo.into(), page: SettingsTab::Webhooks };
    let then = Box::new(move |cx: &mut App| open(account, route, cx));
    let title = format!("Delete the webhook to {}?", short_address(&hook.config.url));
    ask(title, lines, "Delete", account, change, Some(then), window, cx);
}

pub(super) struct Webhooks {
    account: u64,
    repo: String,
    tries: Tries,
}

impl Webhooks {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let mut this = Self { account, repo, tries: Tries::default() };
        start(&mut this, cx);
        this
    }

    fn row(&self, hook: &Hook, cx: &App) -> Stateful<Div> {
        let p = cx.palette();
        let address = short_address(&hook.config.url);
        let code = hook.last_response.as_ref().and_then(|last| last.code);
        let (icon, hex, last) = match code {
            Some(code) if (200..300).contains(&code) => (Octicon::Check, p.fg_success, format!("Last answer {code}")),
            Some(code) => (Octicon::X, p.fg_danger, format!("Last answer {code}")),
            None => (Octicon::Dot, p.fg_muted, "No answer yet".into()),
        };
        let off = (!hook.active).then(|| tag("Off", p.fg_muted, p.border_default).flex_none());
        let open =
            (!hook.checks_tls()).then(|| tag("No certificate check", p.fg_attention, p.fg_attention).flex_none());
        let bare = (!hook.has_secret()).then(|| tag("No secret", p.fg_muted, p.border_default).flex_none());
        let words = vstack(2.)
            .flex_1()
            .min_w_0()
            .child(hstack(8.).flex_wrap().child(strong(address.clone())).children(off).children(open).children(bare));
        let words = words.child(small_note(format!("{} · {last}", event_words(&hook.events)), cx));
        let (account, repo, gone) = (self.account, self.repo.clone(), hook.clone());
        let away = Button::new(("webhook-away", hook.id)).icon(Octicon::Trash).ghost();
        let away = away.accessibility_label(format!("Delete {address}")).on_click(move |_, window, cx| {
            cx.stop_propagation();
            ask_away(account, &repo, &gone, window, cx);
        });
        let row = hstack(12.).id(("webhook", hook.id)).aria_label(address);
        let row = row.py(px(10.)).border_t_1().border_color(color(p.border_muted));
        let row = row.child(octicon(icon, hex).flex_none()).child(words).child(away);
        leads_to(row, self.account, Route::Webhook { repo: self.repo.clone(), id: Some(hook.id) })
    }
}

impl Part for Webhooks {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![hooks::hooks(&self.repo)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Webhooks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let want = hooks::hooks(&self.repo);
        let Some(list) = hub(cx).read(cx).saved::<Vec<Hook>>(self.account, &want) else {
            return missing(self, &want, "GitHub doesn't offer webhooks here.", cx);
        };
        let (account, route) = (self.account, Route::Webhook { repo: self.repo.clone(), id: None });
        let new = Button::new("new-webhook").primary().label("New webhook");
        let new = new.on_click(move |_, _, cx| open(account, route.clone(), cx));
        let none = list.is_empty().then(|| small_note("There are none yet.", cx));
        let body = card("Webhooks", "GitHub calls an address of yours when something happens here.", cx)
            .child(hstack(0.).child(new))
            .children(none)
            .children(list.iter().map(|hook| self.row(hook, cx)));
        scrolled("webhooks-settings", body)
    }
}

/// What the page does with the secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    Keep,
    /// It is typed into the field.
    Type,
    Remove,
}

/// Where the answer to the last request shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Form,
    Deliveries,
}

/// One webhook, or a new one.
pub(super) struct Webhook {
    account: u64,
    repo: String,
    id: Option<u64>,
    /// As GitHub had it when the changes began.
    before: Option<Setup>,
    draft: Setup,
    url: Entity<InputState>,
    secret: Entity<InputState>,
    plan: Plan,
    /// GitHub refused the last request, and the secret left the page with it.
    lost: bool,
    /// The address was taken from GitHub and isn't in its field yet.
    unshown: bool,
    /// Also events that aren't picked.
    all_events: bool,
    /// Events are picked one by one, even if they are only pushes at the moment.
    picking: bool,
    find: Entity<InputState>,
    opened: Option<Entity<Opened>>,
    spot: Spot,
    sent: Sent,
    tries: Tries,
}

impl Webhook {
    pub fn new(account: u64, repo: String, id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let url = cx.new(|cx| InputState::new(window, cx).placeholder("https://example.com/hook"));
        cx.subscribe(&url, |this, url, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.draft.url = url.read(cx).value().trim().to_string();
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            id,
            before: None,
            draft: Setup::default(),
            url,
            secret: Self::secret_field(window, cx),
            plan: if id.is_some() { Plan::Keep } else { Plan::Type },
            lost: false,
            unshown: false,
            all_events: id.is_none(),
            picking: false,
            find: field("Find an event", String::new(), window, cx),
            opened: None,
            spot: Spot::Form,
            sent: Sent::Idle,
            tries: Tries::default(),
        };
        start(&mut this, cx);
        this
    }

    fn secret_field(window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let secret = cx.new(|cx| InputState::new(window, cx).masked(true));
        cx.subscribe(&secret, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        secret
    }

    fn list(&self, cx: &App) -> Option<std::rc::Rc<Vec<Hook>>> {
        hub(cx).read(cx).saved::<Vec<Hook>>(self.account, &hooks::hooks(&self.repo))
    }

    fn hook(&self, cx: &App) -> Option<Hook> {
        self.list(cx)?.iter().find(|hook| Some(hook.id) == self.id).cloned()
    }

    fn changes(&self) -> Vec<(String, bool)> {
        self.before.as_ref().map(|before| differences(before, &self.draft)).unwrap_or_default()
    }

    fn typed(&self, cx: &App) -> bool {
        self.plan == Plan::Type && !self.secret.read(cx).value().is_empty()
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A second click must not find the field empty and save without the secret.
        if self.sent.busy() {
            return;
        }
        let secret = match self.plan {
            Plan::Type if self.typed(cx) => Secret::Set(Hidden::new(self.secret.read(cx).value().to_string())),
            Plan::Remove => Secret::Remove,
            Plan::Type | Plan::Keep => Secret::Keep,
        };
        self.lost = matches!(secret, Secret::Set(_));
        // Its text and what could be undone go with the old field.
        self.secret = Self::secret_field(window, cx);
        self.spot = Spot::Form;
        let setup = self.draft.clone();
        let change = HookChange::Save { id: self.id, before: self.before.clone(), setup: setup.clone(), secret };
        let change = Change::Hook { repo: self.repo.clone(), change };
        let then = move |this: &mut Self, id: Option<u64>, cx: &mut Context<Self>| {
            this.lost = false;
            if this.id.is_none() {
                let repo = this.repo.clone();
                let list = Route::RepoSettings { repo: repo.clone(), page: SettingsTab::Webhooks };
                let route = id.map_or(list, |id| Route::Webhook { repo, id: Some(id) });
                return open(this.account, route, cx);
            }
            this.plan = Plan::Keep;
            this.before = Some(setup);
        };
        send(self, self.account, change, "Saved", then, cx);
    }

    fn ask_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_checked = self.before.as_ref().is_none_or(|before| before.checks_tls);
        let mut lines: Vec<String> = vec![];
        lines.extend((was_checked && !self.draft.checks_tls).then(|| NO_CHECK.into()));
        lines.extend((self.plan == Plan::Remove).then(|| NO_SECRET.into()));
        if lines.is_empty() {
            return self.save(window, cx);
        }
        let view = cx.weak_entity();
        let go = move |window: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.save(window, cx));
        };
        confirm("Make this webhook less safe?", lines, "Save anyway", go, window, cx);
    }

    /// Ping, or a delivery again. GitHub lists the new delivery a moment later.
    fn call(&mut self, change: HookChange, done: &'static str, cx: &mut Context<Self>) {
        let Some(id) = self.id else { return };
        self.spot = Spot::Deliveries;
        let (account, want) = (self.account, hooks::deliveries(&self.repo, id));
        let change = Change::Hook { repo: self.repo.clone(), change };
        let then = move |_: &mut Self, _, cx: &mut Context<Self>| {
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
                cx.update(|cx| renew(account, vec![want], cx));
            })
            .detach();
        };
        send(self, account, change, done, then, cx);
    }

    fn secret_part(&self, hook: Option<&Hook>, cx: &mut Context<Self>) -> Div {
        let has = hook.is_some_and(Hook::has_secret);
        let plan = |id: &'static str, label: &'static str, plan: Plan, cx: &mut Context<Self>| {
            Button::new(id).label(label).on_click(cx.listener(move |this, _, window, cx| {
                this.plan = plan;
                this.lost = false;
                this.secret = Self::secret_field(window, cx);
                cx.notify();
            }))
        };
        let part = vstack(8.).child(strong("Secret"));
        let about = "GitHub signs each call with it, so the server can tell that it's real. It can't be read again.";
        let part = part.child(small_note(about, cx));
        match self.plan {
            Plan::Keep if has => part.child(small_note("There is one. It stays as it is.", cx)).child(
                hstack(8.).flex_wrap().child(plan("secret-change", "Change it", Plan::Type, cx)).child(plan(
                    "secret-remove",
                    "Remove it",
                    Plan::Remove,
                    cx,
                )),
            ),
            Plan::Keep => part.child(small_note("There is none.", cx)).child(hstack(0.).child(plan(
                "secret-change",
                "Add one",
                Plan::Type,
                cx,
            ))),
            Plan::Remove => part.child(trouble("It is removed when you save.", cx)).child(hstack(0.).child(plan(
                "secret-keep",
                "Keep it",
                Plan::Keep,
                cx,
            ))),
            Plan::Type => {
                let input = Input::new(&self.secret).mask_toggle().aria_label("Secret");
                let words = "It left this page when it was sent, and wasn't saved. Type it again.";
                let lost = (self.lost && !self.sent.busy() && !self.typed(cx)).then(|| trouble(words, cx));
                let back = if self.id.is_some() {
                    let label = if has { "Keep the old one" } else { "Go on without" };
                    Some(plan("secret-keep", label, Plan::Keep, cx))
                } else {
                    self.lost.then(|| plan("secret-none", "Go on without", Plan::Type, cx))
                };
                part.child(div().max_w(px(420.)).child(input))
                    .children(lost)
                    .children(back.map(|back| hstack(0.).child(back)))
            }
        }
    }

    fn events(&self, cx: &mut Context<Self>) -> Div {
        const CHOICES: [&str; 3] = ["Only pushes", "Everything", "Events that I pick"];
        let events = &self.draft.events;
        let now = match events.as_slice() {
            [one] if one == "*" => 1,
            [one] if one == "push" && !self.picking => 0,
            _ => 2,
        };
        let view = cx.weak_entity();
        let pick = Button::new("webhook-events").label(CHOICES[now]).dropdown_caret(true);
        let pick = pick.accessibility_label(format!("Sent for: {}", CHOICES[now]));
        let pick = pick.dropdown_menu(move |mut menu, _, _| {
            for (i, words) in CHOICES.into_iter().enumerate() {
                let view = view.clone();
                menu = menu.item(PopupMenuItem::new(words).checked(i == now).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.picking = i == 2;
                        match i {
                            0 => this.draft.events = vec!["push".into()],
                            1 => this.draft.events = vec!["*".into()],
                            // From everything, picking starts with pushes.
                            _ if now == 1 => this.draft.events = vec!["push".into()],
                            _ => {}
                        }
                        cx.notify();
                    });
                }));
            }
            menu
        });
        let part = vstack(8.).child(strong("Sent for")).child(hstack(0.).child(pick));
        if now != 2 {
            return part;
        }
        let needle = self.find.read(cx).value().trim().to_lowercase();
        // Events that Oxel doesn't know stay, and can be taken out.
        let strange = events.iter().filter(|name| !EVENTS.iter().any(|(known, ..)| known == name));
        let strange = strange.map(|name| (name.clone(), event_label(name), ""));
        let known = EVENTS.iter().map(|(name, label, about)| (name.to_string(), label.to_string(), *about));
        let rows: Vec<_> = known
            .chain(strange)
            .filter(|(name, ..)| self.all_events || !needle.is_empty() || events.contains(name))
            .filter(|(name, label, about)| {
                [name.as_str(), label, about].iter().any(|text| text.to_lowercase().contains(&needle))
            })
            .map(|(name, label, about)| {
                let on = events.contains(&name);
                let check = Checkbox::new(SharedString::from(format!("event-{name}"))).label(label).checked(on);
                let check = check.on_change(cx.listener(move |this, on: &bool, _, cx| {
                    this.draft.events.retain(|event| *event != name);
                    if *on {
                        this.draft.events.push(name.clone());
                        this.draft.events.sort();
                    }
                    cx.notify();
                }));
                vstack(2.).w(px(300.)).child(check).child(div().pl(px(24.)).child(small_note(about, cx)))
            })
            .collect();
        let count = match events.len() {
            0 => "Pick at least one.".to_string(),
            1 => "1 is picked.".into(),
            n => format!("{n} are picked."),
        };
        let none = (rows.is_empty() && !needle.is_empty()).then(|| small_note("No event is called that.", cx));
        let more = needle.is_empty().then(|| {
            let label = if self.all_events { "Show only picked events" } else { "Show all events" };
            let more = Button::new("webhook-all-events").label(label);
            hstack(0.).child(more.on_click(cx.listener(|this, _, _, cx| {
                this.all_events = !this.all_events;
                cx.notify();
            })))
        });
        let find = div().max_w(px(300.)).child(Input::new(&self.find).aria_label("Find an event"));
        part.child(find)
            .child(small_note(count, cx))
            .children(none)
            .child(div().flex().flex_wrap().gap_x(px(24.)).gap_y(px(10.)).children(rows))
            .children(more)
    }

    fn form(&self, hook: Option<&Hook>, cx: &mut Context<Self>) -> Div {
        let url = &self.draft.url;
        let wrong = address_trouble(url).filter(|_| !url.is_empty()).map(|why| trouble(why, cx));
        let bare = url.starts_with("http://") && wrong.is_none();
        let bare =
            bare.then(|| trouble("Without https everything is sent unencrypted, for anybody on the way to read.", cx));
        let switch = |id: &'static str, title: &'static str, about: &'static str, on: bool, cx: &App| {
            let words = vstack(2.).flex_1().min_w_0().child(strong(title)).child(small_note(about, cx));
            (words, Switch::new(id).accessibility_label(title).checked(on))
        };
        let (words, tls) = switch(
            "webhook-tls",
            "Check the server's certificate",
            "Leave it on, unless the server has no valid certificate.",
            self.draft.checks_tls,
            cx,
        );
        let tls = hstack(16.).child(words).child(tls.on_click(cx.listener(|this, on: &bool, _, cx| {
            this.draft.checks_tls = *on;
            cx.notify();
        })));
        let (words, active) =
            switch("webhook-active", "On", "Off, it stays here but isn't called.", self.draft.active, cx);
        let active = hstack(16.).child(words).child(active.on_click(cx.listener(|this, on: &bool, _, cx| {
            this.draft.active = *on;
            cx.notify();
        })));
        const KINDS: [(&str, bool); 2] = [("JSON", true), ("A form", false)];
        let json = self.draft.json;
        let view = cx.weak_entity();
        let kind = if json { "JSON" } else { "A form" };
        let kind = Button::new("webhook-kind").label(kind).dropdown_caret(true);
        let kind = kind.accessibility_label("How it is sent").dropdown_menu(move |mut menu, _, _| {
            for (words, value) in KINDS {
                let view = view.clone();
                menu = menu.item(PopupMenuItem::new(words).checked(json == value).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.draft.json = value;
                        cx.notify();
                    });
                }));
            }
            menu
        });
        let title = hook.map_or_else(|| "New webhook".into(), |hook| short_address(&hook.config.url));
        card(title, "GitHub calls this address when something happens here.", cx)
            .child(
                vstack(8.)
                    .child(strong("Address"))
                    .child(Input::new(&self.url).aria_label("Address"))
                    .children(wrong)
                    .children(bare),
            )
            .child(vstack(8.).child(strong("Sent as")).child(hstack(0.).child(kind)))
            .child(self.secret_part(hook, cx))
            .child(self.events(cx))
            .child(tls)
            .child(active)
    }

    fn save_card(&self, hook: Option<&Hook>, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let mut changes = self.changes();
        match self.plan {
            Plan::Type if self.typed(cx) && self.id.is_some() => changes.push(("Another secret".into(), false)),
            Plan::Remove => changes.push(("The secret is removed".into(), true)),
            _ => {}
        }
        let theirs = hook.map(Setup::of);
        let conflict = !self.sent.busy() && !changes.is_empty() && theirs.is_some() && self.before != theirs;
        let conflict = conflict.then(|| {
            let take = Button::new("webhook-theirs").label("Drop my changes");
            let take = take.on_click(cx.listener(move |this, _, _, cx| {
                if let Some(theirs) = &theirs {
                    this.before = Some(theirs.clone());
                    this.draft = theirs.clone();
                    this.unshown = true;
                    cx.notify();
                }
            }));
            let words = "Somebody else changed this webhook in the meantime, so yours can't be saved over it.";
            vstack(8.).child(trouble(words, cx)).child(hstack(0.).child(take))
        });
        let new = self.id.is_none();
        let untyped = self.plan == Plan::Type && !self.typed(cx) && (self.lost || !new);
        let ready = (new || !changes.is_empty())
            && conflict.is_none()
            && !untyped
            && address_trouble(&self.draft.url).is_none()
            && !self.draft.events.is_empty();
        let save = Button::new("webhook-save").primary().label(if new { "Add webhook" } else { "Save changes" });
        let save = save.loading(self.sent.busy()).disabled(!ready || self.sent.busy());
        let save = save.on_click(cx.listener(|this, _, window, cx| this.ask_save(window, cx)));
        let undo = (!new && !changes.is_empty() && conflict.is_none() && !self.sent.busy()).then(|| {
            Button::new("webhook-undo").label("Undo all").on_click(cx.listener(|this, _, window, cx| {
                if let Some(before) = this.before.clone() {
                    this.draft = before;
                    this.unshown = true;
                    this.plan = Plan::Keep;
                    this.secret = Self::secret_field(window, cx);
                    this.picking = false;
                    cx.notify();
                }
            }))
        });
        let said = self.sent.shown(cx).filter(|_| self.spot == Spot::Form);
        // "Saved" is only true as long as nothing else changed.
        let said = said.filter(|_| changes.is_empty() || !matches!(self.sent, Sent::Done(_)));
        let title = match (new, changes.is_empty()) {
            (true, _) => "Add it",
            (_, true) => "No changes yet",
            _ => "Your changes",
        };
        let about =
            if new { "GitHub sends a ping to the address at once." } else { "Nothing is sent before you save." };
        let lines = changes.into_iter().map(|(words, looser)| {
            let (icon, hex) = if looser { (Octicon::Alert, p.fg_attention) } else { (Octicon::Dot, p.fg_muted) };
            hstack(8.).items_start().child(octicon(icon, hex)).child(div().flex_1().min_w_0().child(words))
        });
        card(title, about, cx)
            .children(lines)
            .children(conflict)
            .child(hstack(8.).flex_wrap().child(save).children(undo).children(said))
    }

    fn delivery(&self, id: u64, one: &Delivery, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let open = self.opened.as_ref().filter(|opened| opened.read(cx).id == one.id).cloned();
        let (icon, hex) = if one.ok() { (Octicon::Check, p.fg_success) } else { (Octicon::X, p.fg_danger) };
        let what = one.action.as_ref().map_or_else(|| one.event.clone(), |action| format!("{} · {action}", one.event));
        let again = one.redelivery.then(|| tag("Sent again", p.fg_muted, p.border_default).flex_none());
        let answer = if one.status_code == 0 { one.status.clone() } else { format!("Answer {}", one.status_code) };
        let about = format!("{} · {answer} in {:.2} s", time::ago(&one.delivered_at, time::now()), one.duration);
        let words = vstack(2.).flex_1().min_w_0();
        let words = words.child(hstack(8.).flex_wrap().child(strong(what.clone())).children(again));
        let words = words.child(small_note(about, cx));
        let (delivery, is_open) = (one.id, open.is_some());
        let show = Button::new(("delivery-show", one.id)).ghost().label(if is_open { "Close" } else { "Look" });
        let show = show.accessibility_label(format!("What was sent for {what}"));
        let show = show.on_click(cx.listener(move |this, _, _, cx| {
            this.opened = (!is_open).then(|| {
                let (account, repo) = (this.account, this.repo.clone());
                cx.new(|cx| Opened::new(account, &repo, id, delivery, cx))
            });
            cx.notify();
        }));
        let send = Button::new(("delivery-again", one.id)).label("Send again").disabled(self.sent.busy());
        let send = send.on_click(cx.listener(move |_, _, window, cx| {
            let view = cx.weak_entity();
            let go = move |_: &mut Window, cx: &mut App| {
                let _ =
                    view.update(cx, |this, cx| this.call(HookChange::Again { hook: id, delivery }, "Sent again", cx));
            };
            let lines = vec![
                "The server gets the same event once more. If it deploys or sends mail, it may do so twice.".into(),
            ];
            confirm("Send this delivery again?", lines, "Send again", go, window, cx);
        }));
        let row = hstack(12.).child(octicon(icon, hex).flex_none()).child(words).child(show).child(send);
        vstack(10.).py(px(10.)).border_t_1().border_color(color(p.border_muted)).child(row).children(open)
    }

    fn deliveries(&self, id: u64, cx: &mut Context<Self>) -> AnyElement {
        let want = hooks::deliveries(&self.repo, id);
        let Some(list) = hub(cx).read(cx).saved::<Vec<Delivery>>(self.account, &want) else {
            return missing(self, &want, "GitHub lists no deliveries here.", cx);
        };
        let ping = Button::new("webhook-ping").label("Send a ping").disabled(self.sent.busy());
        let ping = ping.on_click(cx.listener(move |this, _, _, cx| this.call(HookChange::Ping(id), "Ping sent", cx)));
        let said = self.sent.shown(cx).filter(|_| self.spot == Spot::Deliveries);
        let none = list.is_empty().then(|| small_note("Nothing was sent in the last days.", cx));
        card("Last deliveries", "What is in them stays on this page and isn't saved.", cx)
            .child(hstack(8.).flex_wrap().child(ping).children(said))
            .children(none)
            .children(list.iter().map(|one| self.delivery(id, one, cx)))
            .into_any_element()
    }
}

impl Sends for Webhook {
    fn sent(&mut self) -> &mut Sent {
        &mut self.sent
    }
}

impl Part for Webhook {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        let Some(id) = self.id else { return vec![] };
        vec![hooks::hooks(&self.repo), hooks::deliveries(&self.repo, id)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(hook) = self.hook(cx)
            && self.before.as_ref().is_none_or(|before| *before == self.draft)
            && !self.sent.busy()
        {
            let setup = Setup::of(&hook);
            self.before = Some(setup.clone());
            self.draft = setup;
            self.unshown = true;
        }
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Webhook {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hook = self.hook(cx);
        if self.id.is_some() && hook.is_none() {
            if self.list(cx).is_some() {
                return small_note("This webhook doesn't exist any more.", cx).into_any_element();
            }
            return missing(self, &hooks::hooks(&self.repo), "GitHub doesn't offer webhooks here.", cx);
        }
        // The address comes from GitHub after the field was made, or from a newer answer.
        if std::mem::take(&mut self.unshown) && self.url.read(cx).value().trim() != self.draft.url {
            let now = self.draft.url.clone();
            self.url.update(cx, |url, cx| url.set_value(now, window, cx));
        }
        let body = vstack(24.).child(self.form(hook.as_ref(), cx)).child(self.save_card(hook.as_ref(), cx));
        let Some(hook) = hook else { return scrolled("webhook-settings", body) };
        let deliveries = self.deliveries(hook.id, cx);
        let (account, repo) = (self.account, self.repo.clone());
        let away = Button::new("webhook-delete").danger().label("Delete this webhook");
        let away = away.on_click(move |_, window, cx| ask_away(account, &repo, &hook, window, cx));
        let end = card("Delete it", "GitHub stops calling the address.", cx).child(hstack(0.).child(away));
        scrolled("webhook-settings", body.child(deliveries).child(end))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_token_in_an_address_does_not_show() {
        let short = short_address;
        assert_eq!(short("https://hooks.slack.com/services/T01/B02/s3cret"), "hooks.slack.com/services/…");
        assert_eq!(short("https://discord.com/api/webhooks/12/s3cret"), "discord.com/api/…");
        assert_eq!(short("https://example.com/hook"), "example.com/hook");
        assert_eq!(short("https://example.com"), "example.com");
        assert_eq!(short("https://ada:s3cret@example.com:8080/hook"), "example.com:8080/hook");
        for url in ["https://example.com/S3CRET", "https://example.com/hook?key=s3cret", "https://example.com?s3cret"] {
            assert!(!short(url).to_lowercase().contains("s3cret"), "{}", short(url));
        }
    }

    #[test]
    fn addresses_are_checked_before_github_does() {
        assert!(address_trouble("https://example.com/a").is_none() && address_trouble("http://10.0.0.1").is_none());
        for bad in ["", "example.com", "ftp://example.com", "https://", "https:///a", "https://a b.com"] {
            assert!(address_trouble(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn only_dropping_the_check_is_looser_and_no_address_is_repeated() {
        let before = Setup { url: "https://example.com/s3cret".into(), ..Setup::default() };
        let after = Setup {
            url: "https://example.com/other".into(),
            json: false,
            checks_tls: false,
            active: false,
            events: vec!["*".into()],
        };
        let all = differences(&before, &after);
        assert_eq!((all.len(), all.iter().filter(|(_, looser)| *looser).count()), (5, 1));
        assert!(!format!("{all:?}").contains("example.com"));
        assert!(differences(&after, &before).iter().all(|(_, looser)| !looser));
        assert!(differences(&before, &before).is_empty());
    }
}
