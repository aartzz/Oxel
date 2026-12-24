//! The one kind of form for all settings: each row sends its own change at once, and says beside
//! itself how that went. There is no save button, as on github.com.

use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{Action, repo_settings::SettingChange};
use ui::{ActiveLook, Button, Disableable, DropdownMenu, Octicon, PopupMenuItem, Switch, color, octicon};

use crate::{
    bits::{hstack, strong, vstack},
    hub, refused,
    repos::{small_note, trouble},
};

pub(super) struct Form {
    pub account: u64,
    pub repo: String,
    /// Changes of this repository that aren't through yet, or were refused.
    waiting: Vec<(OutboxEntry, SettingChange)>,
    /// What was sent from this page and not refused.
    sent: Vec<SettingChange>,
}

#[derive(Debug, PartialEq)]
pub(super) enum Status {
    Idle,
    Waiting,
    Saving,
    Saved,
    Refused(Box<(OutboxEntry, SettingChange)>),
}

impl Status {
    /// Whether an organization decides this, by what GitHub said when it refused.
    pub fn locked(&self) -> bool {
        matches!(self, Self::Refused(old) if old.0.error.as_deref().is_some_and(is_enforced))
    }
}

fn is_enforced(why: &str) -> bool {
    let why = why.to_ascii_lowercase();
    ["enforced", "organization policy", "enterprise policy"].iter().any(|words| why.contains(words))
}

impl Form {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            if matches!(change, Change::Outbox(account) if *account == this.account) {
                this.reload(cx);
            }
        })
        .detach();
        let mut this = Self { account, repo, waiting: vec![], sent: vec![] };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let entries = hub(cx).read(cx).store.outbox(Some(self.account)).unwrap_or_default();
        let ours = entries.into_iter().filter_map(|entry| match serde_json::from_str(&entry.action) {
            Ok(Action::RepoSetting { repo, change }) if repo == self.repo => Some((entry, change)),
            _ => None,
        });
        self.waiting = ours.collect();
        let failed = |c: &SettingChange| self.waiting.iter().any(|(e, f)| e.state == OutboxState::Failed && f == c);
        self.sent.retain(|change| !failed(change));
        cx.notify();
    }

    /// Changes that were refused, for those that have no row.
    pub fn refused(&self) -> impl Iterator<Item = &(OutboxEntry, SettingChange)> {
        self.waiting.iter().filter(|(entry, _)| entry.state == OutboxState::Failed)
    }

    /// How the last change of the same setting as `like` went.
    pub fn status(&self, like: &SettingChange) -> Status {
        match self.waiting.iter().rfind(|(_, change)| like.replaces(change)) {
            Some(old) if old.0.state == OutboxState::Failed => Status::Refused(Box::new(old.clone())),
            Some((entry, _)) if entry.state == OutboxState::Sending => Status::Saving,
            Some(_) => Status::Waiting,
            None if self.sent.iter().any(|change| like.replaces(change)) => Status::Saved,
            None => Status::Idle,
        }
    }

    pub fn send(&mut self, change: SettingChange, cx: &mut Context<Self>) {
        let engine = hub(cx).read(cx).engine.clone();
        for (old, _) in self.refused().filter(|(_, old)| change.replaces(old)) {
            let _ = engine.take_back(old);
        }
        self.sent.retain(|old| !change.replaces(old));
        let action = Action::RepoSetting { repo: self.repo.clone(), change: change.clone() };
        if engine.act(self.account, action).is_ok() {
            self.sent.push(change);
        }
        self.reload(cx);
    }
}

/// GitHub's reason, with ways on.
pub(super) fn refusal(form: &Entity<Form>, old: &(OutboxEntry, SettingChange), cx: &App) -> Div {
    let (entry, change) = old.clone();
    let error = entry.error.clone().unwrap_or_else(|| "GitHub refused, without saying why".into());
    let (id, away, form) = (entry.id as u64, entry.clone(), form.clone());
    let again = Button::new(("setting-again", id)).small().label("Try again").on_click(move |_, _, cx| {
        form.update(cx, |form, cx| form.send(change.clone(), cx));
    });
    let dismiss = Button::new(("setting-dismiss", id)).small().label("Dismiss").on_click(move |_, _, cx| {
        let _ = hub(cx).read(cx).engine.discard(&away);
    });
    let through_gh = refused::use_gh(entry.account, &error, Some(&entry), cx);
    vstack(8.)
        .pt(px(4.))
        .child(trouble(refused::why(&error), cx))
        .child(hstack(8.).flex_wrap().children(through_gh).child(again).child(dismiss))
}

/// "Saving…" or "Saved", to go beside a control.
pub(super) fn progress(status: &Status, cx: &App) -> Option<Div> {
    let p = cx.palette();
    let words = match status {
        Status::Waiting => "Waiting for GitHub…",
        Status::Saving => "Saving…",
        Status::Saved => {
            return Some(hstack(4.).child(octicon(Octicon::Check, p.fg_success)).child(small_note("Saved", cx)));
        }
        Status::Idle | Status::Refused(_) => return None,
    };
    Some(small_note(words, cx))
}

/// A setting with its control at the right. `like` is any change of this setting.
pub(super) fn row(
    form: &Entity<Form>,
    name: impl Into<SharedString>,
    about: impl Into<SharedString>,
    like: &SettingChange,
    control: impl FnOnce(bool) -> AnyElement,
    cx: &App,
) -> Div {
    let status = form.read(cx).status(like);
    let locked = status.locked().then(|| {
        let p = cx.palette();
        hstack(4.).child(octicon(Octicon::Lock, p.fg_muted)).child(small_note("The organization decides this.", cx))
    });
    let failed = if let Status::Refused(old) = &status { Some(refusal(form, old, cx)) } else { None };
    let about = about.into();
    let words = vstack(2.)
        .flex_1()
        .min_w_0()
        .child(strong(name))
        .when(!about.is_empty(), |d| d.child(small_note(about, cx)))
        .children(locked)
        .children(failed);
    hstack(16.)
        .py(px(12.))
        .border_t_1()
        .border_color(color(cx.palette().border_muted))
        .child(words)
        .children(progress(&status, cx))
        .child(control(status.locked()))
}

/// `None` for `on` means that GitHub didn't say.
pub(super) fn switch(
    form: &Entity<Form>,
    name: &'static str,
    about: impl Into<SharedString>,
    on: Option<bool>,
    change: impl Fn(bool) -> SettingChange + 'static,
    cx: &App,
) -> Div {
    let to = form.clone();
    let like = change(true);
    let control = move |locked: bool| {
        let switch = Switch::new(name).accessibility_label(name).checked(on == Some(true));
        let switch = switch.disabled(on.is_none() || locked).on_click(move |on: &bool, _, cx| {
            to.update(cx, |form, cx| form.send(change(*on), cx));
        });
        switch.into_any_element()
    };
    row(form, name, about, &like, control, cx)
}

/// One of several values. `now` is the place of the current one.
pub(super) fn choice(
    form: &Entity<Form>,
    name: &'static str,
    about: impl Into<SharedString>,
    now: Option<usize>,
    options: Vec<(SharedString, SettingChange)>,
    cx: &App,
) -> Div {
    let Some((_, like)) = options.first().cloned() else { return div() };
    let to = form.clone();
    let control = move |locked: bool| pick(name, now, options, locked, to).into_any_element();
    row(form, name, about, &like, control, cx)
}

/// The button of a choice, without a row around it.
pub(super) fn pick(
    name: impl Into<SharedString>,
    now: Option<usize>,
    options: Vec<(SharedString, SettingChange)>,
    locked: bool,
    form: Entity<Form>,
) -> impl IntoElement {
    let name = name.into();
    let label = now.and_then(|i| options.get(i)).map_or("Choose".into(), |(label, _)| label.clone());
    Button::new(SharedString::from(format!("choice-{name}")))
        .accessibility_label(format!("{name}: {label}"))
        .label(label)
        .dropdown_caret(true)
        .disabled(locked)
        .dropdown_menu(move |mut menu, _, _| {
            for (i, (label, change)) in options.iter().enumerate() {
                let (form, change) = (form.clone(), change.clone());
                let item = PopupMenuItem::new(label.clone()).checked(now == Some(i));
                menu = menu.item(item.on_click(move |_, _, cx| {
                    if now != Some(i) {
                        form.update(cx, |form, cx| form.send(change.clone(), cx));
                    }
                }));
            }
            menu
        })
}
